//! Direct Docker Hub GETs with public address resolution, no SOCKS or
//! environment proxy, no redirect of credentials and no writes to rootfs.
use super::{hex, name, Checked};
use serde_json::Value;
use std::io::{Read, Write};
use std::time::{Duration, Instant};
use ureq::unversioned::transport::DefaultConnector;

const REG: &str = "https://registry-1.docker.io/v2/golddragon86/universal-vpn-core";
const AUTH:&str="https://auth.docker.io/token?service=registry.docker.io&scope=repository:golddragon86/universal-vpn-core:pull";
const OFFLINE: &str =
    "Нет прямого доступа к образу Docker Hub. Проверьте DNS и выход в интернет без VPN";
// Return stable public codes only. Redirect targets can contain signed URLs.
const HUB_RESPONSE: &str = "IMG_HUB_RESPONSE";
const HUB_ID: &str = "IMG_HUB_ID";
const HUB_LAYER: &str = "IMG_HUB_LAYER";
const HUB_REDIRECT: &str = "IMG_HUB_REDIRECT";
const HUB_RANGE: &str = "IMG_HUB_RANGE";
const HUB_GZIP: &str = "IMG_HUB_GZIP";
type ResultOf<T> = Result<T, (&'static str, bool)>;
type Reply = ureq::http::Response<ureq::Body>;

fn cdn(s: &str) -> bool {
    let Ok(url) = url::Url::parse(s) else {
        return false;
    };
    let h = url.host_str().unwrap_or("");
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && (matches!(
            h,
            "production.cloudflare.docker.com" | "production.cloudfront.docker.com"
        ) || h.ends_with(".r2.cloudflarestorage.com"))
}
fn redirect(location: Option<&str>) -> ResultOf<&str> {
    location.filter(|s| cdn(s)).ok_or((HUB_REDIRECT, false))
}

fn verify_blob(status: u16, range: Option<&str>, size: u64, mut body: impl Read) -> ResultOf<()> {
    match status {
        200 => {}
        206 if range == Some(format!("bytes 0-1/{size}").as_str()) => {}
        206 | 416 => return Err((HUB_RANGE, false)),
        300..=399 => return Err((HUB_REDIRECT, false)),
        _ => return Err((HUB_RESPONSE, false)),
    }
    let mut magic = [0u8; 2];
    body.read_exact(&mut magic).map_err(|_| (OFFLINE, true))?;
    if magic != [31, 139] {
        return Err((HUB_GZIP, false));
    }
    Ok(())
}

struct Direct {
    agent: ureq::Agent,
    end: Instant,
}
impl Direct {
    fn get(&self, url: &str, token: &str, partial: bool) -> ResultOf<Reply> {
        let left = self
            .end
            .checked_duration_since(Instant::now())
            .ok_or((OFFLINE, false))?;
        let mut req=self.agent.get(url).header("User-Agent","UvpnC-stream").header("Accept-Encoding","identity")
    .header("Accept","application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.v2+json, application/octet-stream, application/json");
        if !token.is_empty() {
            req = req.header("Authorization", format!("Bearer {token}"));
        }
        if partial {
            req = req.header("Range", "bytes=0-1");
        }
        let response = req
            .config()
            .timeout_global(Some(left.min(Duration::from_secs(8))))
            .build()
            .call()
            .map_err(|e| {
                #[cfg(test)]
                eprintln!(
                    "probe request error {}",
                    match &e {
                        ureq::Error::Io(err) => format!("IO {:?}", err.kind()),
                        ureq::Error::Timeout(t) => format!("timeout {t:?}"),
                        ureq::Error::HostNotFound => "DNS".into(),
                        ureq::Error::Rustls(err) => format!("TLS {err}"),
                        other => format!("{:?}", std::mem::discriminant(other)),
                    }
                );
                let retry = matches!(
                    e,
                    ureq::Error::Io(_)
                        | ureq::Error::Timeout(_)
                        | ureq::Error::HostNotFound
                        | ureq::Error::ConnectionFailed
                );
                let message=match &e {
                    ureq::Error::HostNotFound if !url.starts_with(REG) && url!=AUTH =>
                        "DNS не вернул публичный адрес CDN Docker Hub. Проверьте Fake IP и DNS без VPN",
                    ureq::Error::HostNotFound=>"Проверьте DNS без VPN для auth.docker.io и registry-1.docker.io",
                    ureq::Error::Rustls(_)|ureq::Error::Tls(_)=>"Не удалось подтвердить сертификат Docker Hub",
                    _=>OFFLINE,
                };
                (message, retry)
            })?;
        #[cfg(test)]
        eprintln!(
            "probe {} {}",
            if url == AUTH {
                "token"
            } else if url.starts_with(REG) {
                "registry"
            } else {
                "cdn"
            },
            response.status()
        );
        match response.status().as_u16() {
            200 => Ok(response),
            206 | 301 | 302 | 303 | 307 | 308 if partial => Ok(response),
            408 | 500..=599 => Err((OFFLINE, true)),
            429 => Err(("Исчерпан лимит Docker Hub. Повторите позже", false)),
            401 | 403 | 404 => Err(("Нет доступа к образу Docker Hub или тег отсутствует", false)),
            300..=399 => Err((HUB_REDIRECT, false)),
            416 if partial => Err((HUB_RANGE, false)),
            _ => Err((HUB_RESPONSE, false)),
        }
    }
    fn json(&self, url: &str, token: &str) -> ResultOf<Value> {
        let mut r = self.get(url, token, false)?;
        serde_json::from_reader(r.body_mut().with_config().limit(131072).reader())
            .map_err(|e| (HUB_RESPONSE, e.is_eof() || e.is_io()))
    }
    fn once(&self, tag: &str, id: &str, expected:Option<&[(&str,u64,bool)]>) -> ResultOf<()> {
        let auth = self.json(AUTH, "")?;
        let token = auth["token"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or((HUB_RESPONSE, false))?;
        let manifest = self.json(&format!("{REG}/manifests/{tag}"), token)?;
        for (hash,size) in descriptors(&manifest,id,expected)? {
            self.probe_blob(hash,size,token)?;
        }
        Ok(())
    }
    fn probe_blob(&self,hash:&str,size:u64,token:&str)->ResultOf<()> {
        let mut response = self.get(&format!("{REG}/blobs/sha256:{hash}"), token, true)?;
        for _ in 0..4 {
            if !response.status().is_redirection() {
                break;
            }
            let to = redirect(response
                .headers()
                .get("location")
                .and_then(|h| h.to_str().ok()))?;
            response = self.get(to, "", true)?;
        }
        let (parts, mut body) = response.into_parts();
        let range = parts.headers.get("content-range").and_then(|x| x.to_str().ok());
        verify_blob(parts.status.as_u16(), range, size, body.as_reader())
    }
}
fn descriptors<'a>(manifest:&'a Value,id:&str,expected:Option<&[(&str,u64,bool)]>)->ResultOf<Vec<(&'a str,u64)>>{
    let bad=(HUB_LAYER,false);
    let layers=manifest["layers"].as_array().ok_or((HUB_RESPONSE,false))?;
    if manifest["config"]["digest"]!=format!("sha256:{id}") {return Err((HUB_ID,false))}
    if !matches!(layers.len(),1|3)
        || expected.is_some_and(|e|e.len()!=layers.len()){return Err(bad)}
    let mut total=0;
    let mut missing=Vec::new();
    for (i,d) in layers.iter().enumerate(){
        let hash=d["digest"].as_str().and_then(|v|v.strip_prefix("sha256:")).filter(|v|hex(v,64)).ok_or(bad)?;
        let size=d["size"].as_u64().filter(|n|(2..=48*1024*1024).contains(n)).ok_or(bad)?;
        total+=size;
        if total>48*1024*1024 || layers[..i].iter().any(|a|a["digest"]==d["digest"]){return Err(bad)}
        if let Some(pins)=expected{
            let (digest,bytes,cached)=pins[i];
            if digest!=hash || bytes!=size {return Err(bad)}
            if cached{continue}
        }
        missing.push((hash,size));
    }
    Ok(missing)
}
pub(super) fn check(tag: &str, id: &str) -> Checked<()> {
    check_layers(tag,id,None)
}
pub(super) fn check_layers(tag:&str,id:&str,expected:Option<&[(&str,u64,bool)]>)->Checked<()>{
    if !name(tag) { return Err(HUB_RESPONSE); }
    if !hex(id, 64) { return Err(HUB_ID); }
    let cfg = ureq::Agent::config_builder()
        .proxy(None)
        .https_only(true)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(4)))
        .build();
    let probe = Direct {
        agent: ureq::Agent::with_parts(cfg, DefaultConnector::default(), crate::fetch::External),
        end: Instant::now() + Duration::from_secs(25),
    };
    for attempt in 0..3 {
        match probe.once(tag, id, expected) {
            Ok(()) => return Ok(()),
            Err((msg, retry)) if !retry || attempt == 2 => return Err(msg),
            _ => std::thread::sleep(Duration::from_millis(400 * (attempt + 1))),
        }
    }
    Err(OFFLINE)
}

// One-shot entrypoint inside the verified RAM copy. The VPN is already
// stopped. Only a separate, job-owned scratch directory is mounted.
pub(crate) fn run(args: &str) -> Checked<()> {
    let fields = args.split(':').collect::<Vec<_>>();
    let [tag, id, job] = fields.as_slice() else {
        return Err(HUB_RESPONSE);
    };
    if !hex(job, 32) {
        return Err(HUB_RESPONSE);
    }
    check(tag, id)?;
    let mut f = std::fs::File::create_new("/tmp/direct.txt").map_err(|_| OFFLINE)?;
    f.write_all(job.as_bytes())
        .and_then(|_| f.sync_all())
        .map_err(|_| OFFLINE)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn verifies_order_and_skips_only_pinned_layers() {
        let hashes=["a".repeat(64),"b".repeat(64),"c".repeat(64)];
        let id="e".repeat(64);
        let mut doc=serde_json::json!({"config":{"digest":format!("sha256:{id}")},
            "layers":hashes.iter().map(|h|serde_json::json!({"digest":format!("sha256:{h}"),"size":100})).collect::<Vec<_>>()});
        let pins=[(hashes[0].as_str(),100,true),(hashes[1].as_str(),100,true),(hashes[2].as_str(),100,false)];
        assert_eq!(descriptors(&doc,&id,Some(&pins)).unwrap(),vec![(hashes[2].as_str(),100)]);
        doc["layers"].as_array_mut().unwrap().swap(0,1);
        assert_eq!(descriptors(&doc,&id,Some(&pins)), Err((HUB_LAYER,false)));
        doc["layers"].as_array_mut().unwrap().pop();
        assert_eq!(descriptors(&doc,&id,None), Err((HUB_LAYER,false)));
    }
    #[test]
    fn image_update_hub_rejects_bad_manifests_before_blob_access() {
        let id = "a".repeat(64);
        let hash = "b".repeat(64);
        let mut doc = serde_json::json!({"config":{"digest":format!("sha256:{id}")},
            "layers":[{"digest":format!("sha256:{hash}"),"size":100}]});
        assert_eq!(descriptors(&Value::Null,&id,None),Err((HUB_RESPONSE,false)));
        assert_eq!(descriptors(&doc,&hash,None),Err((HUB_ID,false)));
        let pins = [(hash.as_str(),100,true)];
        doc["layers"][0]["size"]=101.into();
        assert_eq!(descriptors(&doc,&id,Some(&pins)),Err((HUB_LAYER,false)));
        doc["layers"][0]["digest"]="not-a-digest".into();
        assert_eq!(descriptors(&doc,&id,None),Err((HUB_LAYER,false)));
        assert_eq!(check("armv7","invalid"), Err(HUB_ID));
    }
    #[test]
    fn image_update_hub_distinguishes_redirect_range_body_and_io() {
        let data = &[31u8,139][..];
        assert_eq!(redirect(None),Err((HUB_REDIRECT,false)));
        assert_eq!(redirect(Some("https://example.org/blob?signature=secret")),Err((HUB_REDIRECT,false)));
        assert_eq!(verify_blob(307,None,100,data),Err((HUB_REDIRECT,false)));
        assert_eq!(verify_blob(204,None,100,data),Err((HUB_RESPONSE,false)));
        assert_eq!(verify_blob(416,None,100,data),Err((HUB_RANGE,false)));
        assert_eq!(verify_blob(206,None,100,data),Err((HUB_RANGE,false)));
        assert_eq!(verify_blob(206,Some("bytes 0-1/101"),100,data),Err((HUB_RANGE,false)));
        assert_eq!(verify_blob(206,Some("bytes 0-1/100"),100,data),Ok(()));
        assert_eq!(verify_blob(200,None,100,data),Ok(()));
        assert_eq!(verify_blob(200,None,100,&b"<h"[..]),Err((HUB_GZIP,false)));
        assert_eq!(verify_blob(200,None,100,&data[..1]),Err((OFFLINE,true)));
    }
    #[test]
    fn image_update_direct_probe_guards() {
        assert!(cdn("https://production.cloudflare.docker.com/blob"));
        assert!(!cdn(
            "https://production.cloudflare.docker.com.evil.example/blob"
        ));
        assert!(!cdn("https://user@production.cloudflare.docker.com/blob"));
        assert!(!cdn("http://production.cloudflare.docker.com/blob"));
        assert!(check("../tag", &"f".repeat(64)).is_err());
        assert!(run("not:a:job").is_err());
    }
    #[test]
    #[ignore = "Live read-only Docker Hub check of both uncached ARMv7 layers"]
    fn image_update_registry_live_armv7_095() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let doc:Value=serde_json::from_str(include_str!("../../../../../version/0.95rc/universal-vpn/BUILD-INFO.json")).unwrap();
        let row=&doc["images"]["universal-vpn-core-armv7.tar"];
        let expected=row["layers"].as_array().unwrap().iter().enumerate()
            .map(|(i,l)|(l["sha256"].as_str().unwrap(),l["bytes"].as_u64().unwrap(),i==0)).collect::<Vec<_>>();
        check_layers("0.95rc-armv7",row["image_id"].as_str().unwrap(),Some(&expected)).unwrap();
    }

    #[test]
    #[ignore = "Live read-only Docker Hub check"]
    fn image_update_registry_live() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        check(
            "0.92b-armv7",
            "f0e11e68a0c28ec3e2b49b04cdeb24b9c721e6cb430773be099f71626699575b",
        )
        .unwrap();
    }
}
