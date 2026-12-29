//! Discovery never authorizes a write. Re-resolve the exact tag and compare
//! the manifest fingerprint at preview and again at execution.
use super::*;

const PAGE: usize = 20;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReleaseRef {
    pub(super) tag: String,
    pub(super) manifest: String,
}

impl ReleaseRef {
    pub(super) fn endpoint(&self) -> Checked<String> {
        let v = self.tag.strip_prefix('v').and_then(version).ok_or(INVALID)?;
        if v < MIN_VERSION || !valid(&self.manifest) {
            return Err(INVALID);
        }
        Ok(format!("tags/{}", self.tag))
    }

    pub(super) fn verify(&self, tag: &str, hash: &str) -> Checked<()> {
        if self.tag != tag || self.manifest != hash {
            return Err(CHANGED);
        }
        Ok(())
    }
}

// Decode only fields used to build the menu. Avoid retaining release notes,
// uploader details and the rest of the GitHub response in the router's RAM.
#[derive(Deserialize)]
struct Entry {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<ListedAsset>,
}

#[derive(Deserialize)]
struct ListedAsset {
    name: String,
    state: String,
    digest: Option<String>,
    size: u64,
    browser_download_url: String,
}

impl Entry {
    fn hash(&self, name: &str, limit: u64) -> Option<&str> {
        let mut matches = self.assets.iter().filter(|a| a.name == name);
        let a = matches.next()?;
        if matches.next().is_some() || a.state != "uploaded" || !(1..=limit).contains(&a.size)
            || a.browser_download_url != asset_url(&self.tag_name, name)
        {
            return None;
        }
        a.digest.as_deref()?.strip_prefix("sha256:").filter(|h| valid(h))
    }

    fn key(&self, name: &str) -> Option<ReleaseRef> {
        if self.draft || (self.prerelease && !self.tag_name.ends_with("rc")) { return None; }
        self.hash(name, MAX_TAR)?;
        let key = ReleaseRef {
            tag: self.tag_name.clone(),
            manifest: self.hash("BUILD-INFO.json", 128 * 1024)?.to_owned(),
        };
        key.endpoint().ok()?;
        Some(key)
    }
}

fn menu(entries: &[Entry], name: &str, base: &str) -> Vec<Value> {
    let mut keys: Vec<_> = entries.iter().filter_map(|row| row.key(name)).collect();
    keys.sort_by_key(|r| std::cmp::Reverse(version(&r.tag[1..])));
    keys.into_iter().filter(|r| entries.iter().filter(|e| e.tag_name == r.tag).count() == 1)
        .map(|r| {
            let v = version(&r.tag[1..]);
            json!({"release":r,"current":v==version(base),"lower":v<version(base),
                "migration":(v >= Some(REDIRECT)) != (version(base) >= Some(REDIRECT))})
        }).collect()
}

pub(crate) fn list(args: &Value) -> Checked<Value> {
    let page = args["page"].as_u64().filter(|p| (1..=1000).contains(p)).ok_or(INVALID)?;
    let (base, upx) = installed()?;
    let arch = match components::GOARCH {
        "arm" => "armv7",
        cpu @ ("arm64" | "386" | "amd64") => cpu,
        _ => return Err(PLATFORM),
    };
    let platform = format!("{arch}{}", if upx { "-upx" } else { "" });
    let name = format!("universal-vpn-core-{platform}.tar");
    let url = format!("https://api.github.com/repos/{REPO}/releases?per_page={PAGE}&page={page}");
    let mut response = components::github::get(&url, 18, None)?;
    if response.status().as_u16() != 200 { return Err(GH_RESPONSE); }
    let entries: Vec<Entry> = github_json(
        response.body_mut().with_config().limit(4*MIB).reader(),
    )?;
    if entries.len() > PAGE { return Err(GH_RESPONSE); }
    Ok(json!({"ok":true,"base":base,"panel":native::PANEL_VERSION,"platform":platform,
        "items":menu(&entries,&name,&base),"more":entries.len()==PAGE}))
}

pub(crate) fn preview(args: &Value) -> Checked<Value> {
    let key: ReleaseRef = serde_json::from_value(args.clone()).map_err(|_| INVALID)?;
    let (base, upx) = installed()?;
    let r = fetch_release(&base, components::GOARCH, upx, Some(&key))?;
    let same = version(&r.version) == version(&base);
    let problem = r.image_allowed(&base).err();
    let mut item = r.public();
    item["downgrade"] = (version(&r.version) < version(native::PANEL_VERSION)
        || version(&r.version) < version(&base)).into();
    Ok(json!({"ok":true,"item":item,"base":base,"same":same,"github_only":github_only(&r.version)?,
        "image_error":problem,"lower":version(&r.version)<version(&base)}))
}

pub(super) fn github_only(rev: &str) -> Checked<bool> {
    let policy: Value = serde_json::from_str(CONTRACT).map_err(|_| INVALID)?;
    Ok(policy["github_only"].as_array().ok_or(INVALID)?.iter().any(|v| v == rev))
}

impl Selection {
    pub(super) fn intent(&self, panel: &str, base: &str) -> Checked<()> {
        let target = self.tag.strip_prefix('v').and_then(version).ok_or(BAD)?;
        let same = self.component == Kind::Panel && Some(target) == version(panel);
        if same != self.reinstall || same && (self.tag != format!("v{panel}") || self.manifest.is_none()) {
            return Err("Повторно выберите официальный выпуск и подтвердите замену локальной сборки");
        }
        let lower = Some(target) < version(panel) || Some(target) < version(base);
        if lower != self.downgrade || (lower && self.manifest.is_none()) {
            return Err(DOWNGRADE);
        }
        if let Some(hash) = &self.manifest {
            ReleaseRef { tag: self.tag.clone(), manifest: hash.clone() }.endpoint()?;
        }
        Ok(())
    }
}

impl Release {
    pub(super) fn restrict(&mut self, base: &str) {
        let current = version(base);
        let target = version(&self.version);
        // Keep the older TUN component family separate from REDIRECT.
        if current < self.min_image || (current >= Some(REDIRECT)) != (target >= Some(REDIRECT))
            || (target >= Some(REDIRECT) && self.health.is_none())
            || (!self.allow_downgrade && (target < current || target < version(native::PANEL_VERSION)))
        {
            self.component_updates = false;
        }
    }

    pub(super) fn image_allowed(&self, base: &str) -> Checked<()> {
        let current = version(base);
        if current < Some(REDIRECT) || current < self.min_image || self.health.is_none()
            || (version(&self.version) < current && !self.allow_downgrade)
        {
            return Err(MIGRATION);
        }
        if self.image_id.is_none() || self.image_blocks.is_none() || self.image_files.is_none() {
            return Err(MANIFEST_FORMAT);
        }
        Ok(())
    }
}

// Only established historical releases may omit the contract. A new data
// format requires an explicit migration, even if both executables have the same ABI.
pub(super) fn contract(doc: &Value, rev: &str) -> Checked<(Option<String>, bool)> {
    if version(rev).ok_or(INVALID)? < REDIRECT {
        return Ok((None, matches!(rev, "0.8b" | "0.81b" | "0.82b" | "0.83b")));
    }
    if doc["clean_install_required"] != false {
        return Ok((None, false));
    }
    let policy: Value = serde_json::from_str(CONTRACT).map_err(|_| INVALID)?;
    if let Some(old) = policy["historical"][rev].as_str() {
        if doc.get("update").is_some() { return Err(INVALID); }
        return Ok((Some(old.to_owned()), true));
    }
    let target = &doc["update"];
    let template = &policy["template"];
    if target["schema"] != template["schema"] || target["data"] != template["data"]
        || target["health"] != template["health"] || !target["allow_downgrade"].is_boolean()
        || doc.get("min_image_version").is_none()
    {
        return Ok((None, false));
    }
    Ok((Some("receipt-v1".into()), target["allow_downgrade"] == true))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_tag_and_digest_no_user_urls() {
        let mut key = ReleaseRef{tag:"v0.92b".into(),manifest:"a".repeat(64)};
        assert_eq!(key.endpoint().unwrap(), "tags/v0.92b");
        assert_eq!(key.verify("v0.93b",&key.manifest),Err(CHANGED));
        assert_eq!(key.verify("v0.92b",&"b".repeat(64)),Err(CHANGED));
        for tag in ["v0.92b/../../","latest","0.92b","v0.77b","v0.92b?x"] {
            key.tag=tag.into();
            assert!(key.endpoint().is_err());
        }
        assert!(serde_json::from_value::<ReleaseRef>(json!({"tag":"v0.92b","manifest":"a".repeat(64),"url":"x"})).is_err());
    }

    #[test]
    fn discovery_requires_unique_matching_uploaded_assets() {
        let name="universal-vpn-core-arm64-upx.tar";
        let entry=|tag:&str| {
            let asset=|n:&str| json!({"name":n,"state":"uploaded","size":1000,
                "digest":format!("sha256:{}","a".repeat(64)),"browser_download_url":asset_url(tag,n)});
            serde_json::from_value::<Entry>(json!({"tag_name":tag,"draft":false,"prerelease":false,
                "assets":[asset(name),asset("BUILD-INFO.json")]})).unwrap()
        };
        let mut rows=vec![entry("v0.9b"),entry("v0.92b"),entry("v0.91b"),entry("v0.8b"),
            entry("v0.93b"),entry("v0.94b"),entry("v0.95b"),entry("v0.95b")];
        rows[3].prerelease=true;
        rows[4].draft=true;
        rows[5].assets[1].digest=None;
        let out=menu(&rows,name,"0.91b");
        assert_eq!(out.len(),3);
        assert_eq!(out[0]["release"]["tag"],"v0.92b");
        assert_eq!(out[1]["current"],true);
        assert_eq!(out[2]["lower"],true);
        let mut rc=entry("v0.95rc");
        rc.prerelease=true;
        rows.push(rc);
        assert_eq!(menu(&rows,name,"0.94b")[0]["release"]["tag"],"v0.95rc");
        rows.remove(7); // Leave just one eligible v0.95b.
        let out=menu(&rows,name,"0.95rc");
        assert_eq!(out[0]["release"]["tag"],"v0.95b");
        assert_eq!(out[0]["lower"],false);
        assert_eq!(out[1]["current"],true);
        assert!(menu(&rows,"universal-vpn-core-386.tar","0.9b").is_empty());
    }
}
