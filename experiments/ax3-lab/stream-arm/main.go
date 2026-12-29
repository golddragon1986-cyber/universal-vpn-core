// The job receives only a nonce. Paths, releases and digests come from the build.
package main

import (
	"archive/tar"
	"bufio"
	"bytes"
	"compress/gzip"
	"crypto/sha256"
	"crypto/tls"
	"crypto/x509"
	_ "embed"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"os"
	"path"
	"runtime"
	"runtime/debug"
	"strings"
	"syscall"
	"time"
)

//go:embed trusted.json.gz
var refs []byte

//go:embed roots.pem
var roots []byte

type Entry struct {
	GID              int
	Name, Link, SHA  string
	Kind, Mode, Size int64
}
type Layer struct {
	Layer, Uncompressed string
	Bytes               int64
	Files               []Entry
}
type Plan struct {
	Tag, Seed, Arch, Manifest, Config string
	Old                               map[string]string
	Layers                            []Layer
}

var plan Plan
var block = make([]byte, 64*1024)

func check(ok bool, reason string) {
	if !ok {
		panic(reason)
	}
}
func must(e error) {
	if e != nil {
		panic(e)
	}
}
func hash(b []byte) string { return fmt.Sprintf("%x", sha256.Sum256(b)) }
func digest(r io.Reader) (string, int64) {
	h := sha256.New()
	n, e := io.CopyBuffer(h, r, block)
	must(e)
	return hex.EncodeToString(h.Sum(nil)), n
}
func load() {
	zr, e := gzip.NewReader(bytes.NewReader(refs))
	must(e)
	must(json.NewDecoder(zr).Decode(&plan))
	must(zr.Close())
	count := 0
	for _, part := range plan.Layers {
		check(len(part.Files) > 0 && part.Bytes > 0, "empty layer")
		count += len(part.Files)
	}
	check((len(plan.Layers) == 1 || len(plan.Layers) == 3) && count > 1000 && len(plan.Old) >= 4, "incomplete pins")
	check(plan.Arch == runtime.GOARCH, "helper platform mismatch")
}
func next(t *tar.Reader) *tar.Header {
	h, e := t.Next()
	if e == io.EOF {
		return nil
	}
	must(e)
	return h
}
func verify() string {
	f, e := os.Open("/cache/old.tar")
	must(e)
	defer f.Close()
	st, e := f.Stat()
	must(e)
	check(st.Mode().IsRegular() && st.Size() > 1024*1024 && st.Size() < 55*1024*1024 && st.Size()%512 == 0, "bad archive size")
	// RouterOS 7.25.1 stops at the block boundary after ros-container.json.
	// Check the final record and all referenced blobs, not optional zero blocks.
	type desc struct {
		Digest string
		Size   int64
	}
	var index struct{ Manifests []desc }
	var manifest struct {
		Config desc
		Layers []desc
	}
	var config struct{ Architecture, OS, Variant string }
	var ros struct{ RootLayer string }
	blobs := map[string]int64{}
	docs := map[string][]byte{}
	compressed := map[string]bool{}
	full := sha256.New()
	r := io.TeeReader(f, full)
	t := tar.NewReader(r)
	seen := map[string]bool{}
	layers := 0
	cnt := 0
	regs := 0
	diffs := 0
	meta := false
	for h := next(t); h != nil; h = next(t) {
		if h.Typeflag == tar.TypeDir {
			continue
		}
		check(h.Typeflag == tar.TypeReg && h.Size <= 55*1024*1024, "unknown archive item")
		name := strings.TrimPrefix(h.Name, "./")
		check(!meta, "member after RouterOS trailer")
		if name == "ros-container.json" {
			meta = true
		}
		ref := strings.TrimPrefix(name, "blobs/sha256/")
		bh := sha256.New()
		in := bufio.NewReaderSize(io.TeeReader(t, bh), 32*1024)
		magic, _ := in.Peek(2)
		if len(magic) == 2 && magic[0] == 0x1f && magic[1] == 0x8b {
			compressed["sha256:"+ref] = true
			layers++
			gz, e := gzip.NewReader(in)
			must(e)
			limit := &io.LimitedReader{R: gz, N: 115 * 1024 * 1024}
			inner := tar.NewReader(limit)
			for a := next(inner); a != nil; a = next(inner) {
				cnt++
				check(cnt < 10000, "too many members")
				key := strings.TrimPrefix(a.Name, "./")
				if a.Typeflag == tar.TypeReg {
					regs++
					if pin, ok := plan.Old[key]; ok {
						got, _ := digest(inner)
						check(got == pin, "old binary mismatch "+key)
						seen[key] = true
					}
				}
			}
			_, e = io.CopyBuffer(io.Discard, limit, block)
			must(e)
			check(limit.N > 0, "overflow")
			must(gz.Close())
			fmt.Println("UVS layer", layers, "members", cnt, "expanded", 115*1024*1024-limit.N)
		} else if h.Size > 1024*1024 {
			panic("unexpected non-gzip member")
		} else {
			data, err := io.ReadAll(in)
			must(err)
			switch name {
			case "index.json":
				must(json.Unmarshal(data, &index))
			case "ros-container.json":
				must(json.Unmarshal(data, &ros))
			default:
				if ref != name {
					docs["sha256:"+ref] = data
				}
			}
		}
		_, e = io.CopyBuffer(io.Discard, in, block)
		must(e)
		if len(ref) == 64 && ref != name {
			check(hex.EncodeToString(bh.Sum(nil)) == ref, "blob hash mismatch")
			_, found := blobs["sha256:"+ref]
			check(!found, "duplicate blob")
			blobs["sha256:"+ref] = h.Size
			diffs++
		}
		fmt.Println("UVS outer", path.Base(name)[:min(14, len(path.Base(name)))], h.Size)
	}
	_, e = io.CopyBuffer(io.Discard, r, block)
	must(e)
	check(meta && (layers == 2 || layers == 4) && regs > 900 && len(seen) == len(plan.Old), "rollback incomplete")
	valid := func(d desc) bool { return d.Size > 0 && blobs[d.Digest] == d.Size }
	check(len(index.Manifests) == 1 && valid(index.Manifests[0]), "index mismatch")
	must(json.Unmarshal(docs[index.Manifests[0].Digest], &manifest))
	check(valid(manifest.Config) && len(manifest.Layers)+1 == layers, "manifest mismatch")
	check(compressed["sha256:"+ros.RootLayer], "missing writable layer")
	delete(compressed, "sha256:"+ros.RootLayer)
	for _, l := range manifest.Layers {
		check(valid(l) && compressed[l.Digest], "layer mismatch")
		delete(compressed, l.Digest)
	}
	check(len(compressed) == 0, "unreferenced layer")
	must(json.Unmarshal(docs[manifest.Config.Digest], &config))
	check(config.Architecture == plan.Arch && config.OS == "linux" && validVariant(plan.Arch, config.Variant), "wrong platform")
	fmt.Println("UVS VERIFIED", st.Size(), layers, cnt, diffs, len(seen), hex.EncodeToString(full.Sum(nil)))
	return strings.TrimPrefix(manifest.Config.Digest, "sha256:")
}

//go:embed seed.tar
var seed []byte

func publish(name, result string) {
	f, e := os.OpenFile(name+".part", os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0600)
	must(e)
	_, e = f.WriteString(result)
	must(e)
	must(f.Sync())
	must(f.Close())
	must(os.Rename(name+".part", name))
}
func makeTool() {
	src, e := os.Open("/proc/self/exe")
	must(e)
	defer src.Close()
	dst, e := os.OpenFile("/tools/uv-install", os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0755)
	must(e)
	_, e = io.CopyBuffer(dst, src, block)
	must(e)
	must(dst.Sync())
	must(dst.Chmod(0755))
	must(dst.Close())
	fmt.Println("UVS runner ready")
}
func client() *http.Client {
	pool := x509.NewCertPool()
	check(pool.AppendCertsFromPEM(roots), "CA")
	return &http.Client{Timeout: 180 * time.Second, Transport: &http.Transport{
		Proxy: nil, DisableCompression: true, MaxIdleConnsPerHost: 1,
		DialContext: directDial, TLSHandshakeTimeout: 12 * time.Second, ResponseHeaderTimeout: 15 * time.Second,
		TLSClientConfig: &tls.Config{RootCAs: pool, MinVersion: tls.VersionTLS12}},
		CheckRedirect: func(req *http.Request, via []*http.Request) error {
			host := req.URL.Hostname()
			if len(via) > 4 || req.URL.Scheme != "https" || !(host == "production.cloudflare.docker.com" || host == "production.cloudfront.docker.com" || strings.HasSuffix(host, ".r2.cloudflarestorage.com")) {
				return fmt.Errorf("redirect refused")
			}
			req.Header.Del("Authorization")
			return nil
		}}
}

const repo = "golddragon86/universal-vpn-core"
const api = "https://registry-1.docker.io/v2/" + repo + "/"

func resolve(c *http.Client) string {
	var auth struct{ Token string }
	must(json.Unmarshal(small(c, "https://auth.docker.io/token?service=registry.docker.io&scope=repository:"+repo+":pull", ""), &auth))
	check(len(auth.Token) > 0, "no Docker token")
	check(hash(small(c, api+"manifests/"+plan.Tag, auth.Token)) == plan.Manifest, "manifest changed")
	check(hash(small(c, api+"blobs/sha256:"+plan.Config, auth.Token)) == plan.Config, "config changed")
	fmt.Println("UVS manifest and config pinned")
	return auth.Token
}
func flush(f *os.File) {
	must(f.Sync())
	// Linux POSIX_FADV_DONTNEED. The all-zero offset and length refer to
	// the entire file. The ARM EABI places advice before the two off64_t's.
	switch runtime.GOARCH {
	case "arm":
		syscall.Syscall6(270, f.Fd(), 4, 0, 0, 0, 0)
	case "386":
		syscall.Syscall6(272, f.Fd(), 0, 0, 0, 0, 4)
	case "arm64":
		syscall.Syscall6(223, f.Fd(), 0, 0, 4, 0, 0)
	case "amd64":
		syscall.Syscall6(221, f.Fd(), 0, 0, 4, 0, 0)
	}
}

type counter struct {
	r io.Reader
	n int64
}

func (c *counter) Read(p []byte) (int, error) { n, e := c.r.Read(p); c.n += int64(n); return n, e }
func stream() {
	b, e := os.ReadFile("/.uvstream-seed")
	must(e)
	check(string(b) == plan.Config, "wrong seed")
	for _, file := range []string{"/mihomo", "/bin/sh", "/usr/local/bin/uvpnc-lab"} {
		_, e := os.Lstat(file)
		check(os.IsNotExist(e), "refusing populated root")
	}
	c := client()
	tok := resolve(c)
	for _, part := range plan.Layers {
		writeLayer(c, tok, part)
	}
	publish("/.uvstream-installed", plan.Seed+"/"+plan.Config)
	syscall.Sync()
	fmt.Println("UVS INSTALLED layers", len(plan.Layers))
}

func writeLayer(c *http.Client, tok string, part Layer) {
	res := newLayer(c, api+"blobs/sha256:"+part.Layer, tok, part.Bytes)
	defer res.Close()
	ch := sha256.New()
	dh := sha256.New()
	source := &counter{r: io.LimitReader(res, part.Bytes+1)}
	gz, e := gzip.NewReader(io.TeeReader(source, ch))
	must(e)
	u := &io.LimitedReader{R: io.TeeReader(gz, dh), N: 95 * 1024 * 1024}
	t := tar.NewReader(u)
	root, e := os.OpenRoot("/")
	must(e)
	defer root.Close()
	var written int64
	progress := int64(0)
	for _, p := range part.Files {
		h := next(t)
		check(h != nil && strings.TrimSuffix(h.Name, "/") == p.Name && h.Size == p.Size && int64(h.Typeflag) == p.Kind && h.Mode == p.Mode && h.Linkname == p.Link, "untrusted path or type")
		check(h.Uid == 0 && h.Gid == p.GID && path.Clean(p.Name) == p.Name && !strings.HasPrefix(p.Name, "/") && !strings.HasPrefix(p.Name, ".."), "invalid entry")
		if p.Name == "etc/mihomo" || p.Name == "dev" || p.Name == "proc" || p.Name == "sys" || p.Name == "tools" || strings.HasPrefix(p.Name, "dev/") {
			check(h.Typeflag == tar.TypeDir, "runtime mount")
			continue
		}
		check(!strings.HasPrefix(p.Name, "etc/mihomo/") && !strings.HasPrefix(p.Name, "proc/") && !strings.HasPrefix(p.Name, "sys/") && !strings.HasPrefix(p.Name, "tools/"), "mount conflict")
		mode := os.FileMode(p.Mode & 0777)
		if p.Mode&01000 != 0 {
			mode |= os.ModeSticky
		}
		switch h.Typeflag {
		case tar.TypeDir:
			must(root.MkdirAll(p.Name, mode.Perm()))
			must(root.Chmod(p.Name, mode))
		case tar.TypeSymlink:
			must(root.Symlink(p.Link, p.Name))
		case tar.TypeReg:
			if p.Name == "etc/hosts" || p.Name == "etc/resolv.conf" || p.Name == "etc/hostname" {
				sum, _ := digest(t)
				check(sum == p.SHA, "bad runtime file")
				continue
			}
			f, err := root.OpenFile(p.Name, os.O_CREATE|os.O_WRONLY|os.O_EXCL, 0600)
			must(err)
			fhash := sha256.New()
			var n int64
			for n < p.Size {
				k, err := t.Read(block)
				if k > 0 {
					_, e = f.Write(block[:k])
					must(e)
					fhash.Write(block[:k])
					n += int64(k)
					written += int64(k)
				}
				if err != nil && err != io.EOF {
					must(err)
				}
				check(k > 0 || n == p.Size, "short member")
				if written-progress >= 1024*1024 {
					flush(f)
					progress = written
					if written%(8*1024*1024) < 128*1024 {
						fmt.Println("UVS progress received", source.n, "written", written)
					}
				}
			}
			check(hex.EncodeToString(fhash.Sum(nil)) == p.SHA, "content mismatch "+p.Name)
			if p.GID != 0 {
				must(f.Chown(-1, p.GID))
			}
			must(f.Chmod(mode))
			if p.Size >= 131072 {
				flush(f)
			}
			must(f.Close())
		default:
			panic("unsupported file type")
		}
	}
	check(next(t) == nil, "trailing entries")
	_, e = io.CopyBuffer(io.Discard, u, block)
	must(e)
	must(gz.Close())
	check(u.N > 0 && source.n == part.Bytes && hex.EncodeToString(ch.Sum(nil)) == part.Layer && hex.EncodeToString(dh.Sum(nil)) == part.Uncompressed, "layer mismatch")
	fmt.Println("UVS layer received", source.n, "written", written, "files", len(part.Files), "layer", part.Layer)
}
func main() {
	debug.SetMemoryLimit(12 * 1024 * 1024)
	defer func() {
		if e := recover(); e != nil {
			fmt.Println("UVS FAIL", e)
			os.Exit(1)
		}
	}()
	load()
	check(len(os.Args) == 2, "expected action")
	action, job, ok := strings.Cut(os.Args[1], "-")
	nonce, err := hex.DecodeString(job)
	check(ok && err == nil && len(nonce) == 16, "missing job")
	switch action {
	case "prepare":
		id := verify()
		c := client()
		tok := resolve(c)
		for _, part := range plan.Layers {
			must(probeLayer(c, api+"blobs/sha256:"+part.Layer, tok, part.Bytes))
		}
		makeTool()
		must(os.WriteFile("/tools/seed.tar", seed, 0600))
		publish("/tools/verified.txt", job+"/"+plan.Config+"/"+id)
	case "stream":
		stream()
		publish("/tools/installed.txt", job+"/"+plan.Config)
	default:
		panic("unknown action")
	}
}
