"""Verify the official OCI archives and publish immutable Docker Hub tags."""
import argparse
import base64
import getpass
import sys
import hashlib
import http.client
import json
from pathlib import Path
import tarfile
import time
import urllib.parse

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from oci_layers import read_layers, image_path

if __package__:
    from .dockerhub import KIT, VERSION, images, repository
else:
    from dockerhub import KIT, VERSION, images, repository

HOST = "registry-1.docker.io"
AUTH = "auth.docker.io"
MANIFEST = "application/vnd.oci.image.manifest.v1+json"
INDEX = "application/vnd.oci.image.index.v1+json"
ACCEPT = ", ".join([MANIFEST, INDEX, "application/vnd.docker.distribution.manifest.v2+json",
                    "application/vnd.docker.distribution.manifest.list.v2+json"])


def require(ok, message):
    if not ok:
        raise ValueError(message)


def sha(data):
    return "sha256:" + hashlib.sha256(data).hexdigest()


def encode(obj):
    return json.dumps(obj, sort_keys=True, separators=(",", ":")).encode()


def read_image(archive, item):
    data = archive.read_bytes()
    require(len(data) == item["bytes"] and sha(data)[7:] == item["sha256"],
            f"Wrong release TAR {archive.name}")
    with tarfile.open(archive, mode="r:") as t:
        require(len(t.getnames()) == len(set(t.getnames())), "Duplicate entry")
        def blob(desc):
            digest = desc["digest"]
            data = t.extractfile("blobs/sha256/" + digest[7:]).read()
            require(sha(data) == digest and len(data) == desc["size"], "Bad OCI digest")
            return data
        [ref] = json.load(t.extractfile("index.json"))["manifests"]
        platform = ref["platform"]
        expected = "/".join(platform[k] for k in ("os", "architecture", "variant") if k in platform)
        require(expected == item["platform"] and ref["mediaType"] == MANIFEST, "Wrong platform")
        manifest = blob(ref)
        doc = json.loads(manifest)
        config = blob(doc["config"])
        cfg = json.loads(config)
        require(all(cfg.get(k) == platform.get(k) for k in ("os", "architecture", "variant")), "Bad config")
        require(sha(config)[7:] == item["image_id"], "Wrong RouterOS image-id")
        parts = [part for part, _ in read_layers(doc, cfg, item, blob)]
    return ref, manifest, (config, *parts)


def prepare(folder):
    info = json.loads((folder / "BUILD-INFO.json").read_bytes())
    releases = images(info)
    plans = []
    for tag, item in sorted(releases.items()):
        filename = "universal-vpn-core-" + tag.split("-",1)[1] + ".tar"
        path = image_path(folder, filename, info["images"][filename])
        desc, manifest, _ = read_image(path, item)
        plans.append((tag, desc, manifest, path, item))
    groups = {}
    for suffix in ("", "-upx"):
        refs = [ref for tag, ref, *_ in plans if tag.endswith("-upx") == bool(suffix)]
        require(len(refs) == 4, "Expected four platforms")
        groups[plans[0][0].split("-",1)[0]+suffix] = encode(dict(schemaVersion=2, mediaType=INDEX, manifests=refs))
    return plans, groups


def exchange(host, method, path, auth="", body=None, typ=None):
    require(host in (HOST, AUTH, "hub.docker.com") and path.startswith("/"), "Invalid host")
    headers = {"User-Agent": "UvpnC-OCI/0.93", "Accept": ACCEPT if host == HOST else "application/json"}
    if auth:
        headers["Authorization"] = auth
    if typ:
        headers["Content-Type"] = typ
    for attempt in range(3):
        c = http.client.HTTPSConnection(host, timeout=160)
        try:
            c.request(method, path, body=body, headers=headers)
            r = c.getresponse()
            result = r.status, {k.lower(): v for k,v in r.getheaders()}, r.read()
            if r.status not in (502,503,504) or attempt == 2 or method not in ("GET","HEAD"):
                return result
        except (OSError, http.client.HTTPException):
            if attempt == 2 or method not in ("HEAD","GET"):
                raise
        finally:
            c.close()
        time.sleep(2**attempt)


class Registry:
    def __init__(self, repo, pat=None):
        self.repo = repository(repo)
        self.prefix = "/v2/" + repo + "/"
        self.pat = pat
        self.expires = 0

    def request(self, method, path, body=None, typ=None):
        if time.monotonic() >= self.expires:
            basic = ""
            if self.pat:
                account = self.repo.split("/")[0]
                basic = "Basic " + base64.b64encode((account + ":" + self.pat).encode()).decode()
            scope = "repository:" + self.repo + (":pull,push" if self.pat else ":pull")
            url = "/token?" + urllib.parse.urlencode(dict(service="registry.docker.io",scope=scope))
            status, _, reply = exchange(AUTH, "GET", url, basic)
            require(status == 200, f"Registry authorization HTTP {status}")
            token = json.loads(reply)
            self.bearer = "Bearer " + token["token"]
            self.expires = time.monotonic() + max(1, token.get("expires_in", 300) - 60)
        return exchange(HOST, method, self.prefix + path, self.bearer, body, typ)

    def exists(self, tag, data):
        status, headers, _ = self.request("HEAD", "manifests/" + tag)
        if status == 404:
            return False
        require(status == 200, f"{tag} HEAD HTTP {status}")
        require(headers.get("docker-content-digest") == sha(data), f"Refusing to overwrite {tag}")
        return True

    def push_blob(self, data):
        digest = sha(data)
        code, h, _ = self.request("HEAD", "blobs/" + digest)
        if code == 200:
            require(int(h["content-length"]) == len(data), "Unexpected blob size")
            return
        require(code == 404, f"Blob HEAD HTTP {code}")
        status, h, _ = self.request("POST","blobs/uploads/",b"")
        require(status == 202, f"Start upload HTTP {status}")
        url = urllib.parse.urlsplit(urllib.parse.urljoin("https://"+HOST+"/", h["location"]))
        require(url.scheme == "https" and url.netloc == HOST and url.path.startswith(self.prefix+"blobs/uploads/"),
                "Untrusted upload target")
        query = (url.query + "&" if url.query else "") + urllib.parse.urlencode(dict(digest=digest))
        status, h, _ = self.request("PUT", url.path[len(self.prefix):]+"?"+query,data,"application/octet-stream")
        require(status == 201 and h.get("docker-content-digest") == digest, f"Upload HTTP {status}")

    def publish(self, tag, data, blobs=()):
        if not self.exists(tag,data):
            for part in blobs:
                self.push_blob(part)
            if not self.exists(tag,data):
                status,h,_=self.request("PUT","manifests/"+tag,data,json.loads(data)["mediaType"])
                require(status == 201 and h.get("docker-content-digest")==sha(data),f"{tag} PUT HTTP {status}")
        print(tag, sha(data), flush=True)

    def verify(self, tag, data):
        code,h,body=self.request("GET","manifests/"+tag)
        require(code==200 and h.get("docker-content-digest")==sha(data) and body==data,
                f"Anonymous verification failed for {tag}: HTTP {code}")
        print("Verified",tag,sha(body),flush=True)


def publish(repo, folder, pat=None, aliases=False, verify=False):
    plans, groups = prepare(folder)
    if aliases:
        version = plans[0][0].split("-",1)[0]
        groups.update({"latest":groups[version],"upx":groups[version+"-upx"]})
    all_tags = {tag: m for tag, _, m, *_ in plans} | groups
    if pat:
        registry = Registry(repo, pat)
        for tag, payload in all_tags.items():
            registry.exists(tag, payload)
        for tag, _, m, path, item in plans:
            _, _, blobs = read_image(path, item)
            registry.publish(tag, m, blobs)
        for tag, payload in groups.items():
            registry.publish(tag,payload)
    if verify or pat:
        registry = Registry(repo)
        for tag, payload in all_tags.items():
            registry.verify(tag,payload)
    else:
        for tag, payload in all_tags.items():
            print("Local",tag,sha(payload))


if __name__ == "__main__":
    cli=argparse.ArgumentParser(description=__doc__)
    cli.add_argument("repo",type=repository)
    cli.add_argument("folder",type=Path)
    cli.add_argument("--aliases",action="store_true",help="also seed latest and upx if absent")
    mode=cli.add_mutually_exclusive_group()
    mode.add_argument("--push",action="store_true",help="publish using a Docker PAT and verify anonymously")
    mode.add_argument("--verify",action="store_true",help="verify anonymously")
    args=cli.parse_args()
    secret=getpass.getpass("Docker Hub PAT: ") if args.push else None
    publish(args.repo,args.folder,secret,args.aliases,args.verify)
