package main

import (
	"context"
	"crypto/x509"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"time"
)

func validVariant(arch, v string) bool {
	switch arch {
	case "arm":
		return v == "v7"
	case "arm64":
		return v == "" || v == "v8"
	case "386", "amd64":
		return v == ""
	}
	return false
}

// A fresh helper has no VPN client and no proxy settings. Do not follow
// fake-IP DNS answers back into the tunnel that is being replaced.
func directDial(ctx context.Context, network, address string) (net.Conn, error) {
	var d net.Dialer
	d.Timeout = 10 * time.Second
	host, port, e := net.SplitHostPort(address)
	if e != nil {
		return nil, e
	}
	ips, e := net.DefaultResolver.LookupIPAddr(ctx, host)
	if e != nil {
		return nil, e
	}
	for _, a := range ips {
		ip := a.IP.To4()
		if ip == nil || !ip.IsGlobalUnicast() || ip.IsPrivate() || (ip[0] == 198 && (ip[1] == 18 || ip[1] == 19)) || (ip[0] == 100 && ip[1] >= 64 && ip[1] <= 127) {
			continue
		}
		conn, err := d.DialContext(ctx, "tcp4", net.JoinHostPort(ip.String(), port))
		if err == nil {
			return conn, nil
		}
	}
	return nil, errors.New("no direct registry connection")
}

var pause = time.Sleep

const attempts = 3

func delay(n int) {
	fmt.Println("UVS retry", n+1)
	pause(time.Duration(n*n) * time.Second)
}

// Never include the request URL or a redirected URL with signed query
// parameters in a container log.
func request(c *http.Client, url, token, span string) (*http.Response, bool, error) {
	req, e := http.NewRequest("GET", url, nil)
	if e != nil {
		return nil, false, errors.New("bad registry URL")
	}
	if token != "" {
		req.Header.Set("Authorization", "Bearer "+token)
	}
	if span != "" {
		req.Header.Set("Range", span)
	}
	req.Header.Set("Accept", "application/vnd.oci.image.manifest.v1+json, application/octet-stream, application/json")
	req.Header.Set("Accept-Encoding", "identity")
	req.Header.Set("User-Agent", "UvpnC-stream")
	r, e := c.Do(req)
	if e != nil {
		var cert x509.UnknownAuthorityError
		var host x509.HostnameError
		retry := !errors.As(e, &cert) && !errors.As(e, &host)
		return nil, retry, fmt.Errorf("registry transport %T", e)
	}
	if r.StatusCode == 200 || (span != "" && r.StatusCode == 206) {
		return r, false, nil
	}
	r.Body.Close()
	return nil, r.StatusCode == 408 || r.StatusCode >= 500, fmt.Errorf("registry HTTP %d", r.StatusCode)
}
func small(c *http.Client, url, tok string) []byte {
	var last error
	for n := 0; n < attempts; n++ {
		if n > 0 {
			delay(n)
		}
		r, again, e := request(c, url, tok, "")
		if e != nil {
			last = e
			if !again {
				break
			}
			continue
		}
		b, err := io.ReadAll(io.LimitReader(r.Body, 128*1024))
		r.Body.Close()
		if err != nil {
			last = err
			continue
		}
		if len(b) >= 128*1024 {
			panic("metadata too large")
		}
		return b
	}
	panic(last)
}

// Probe the real layer (including registry -> CDN redirects) before discarding
// the old root. Closing a 200 response early also works without Range support.
func probeLayer(c *http.Client, url, tok string, size int64) error {
	var last error
	for n := 0; n < attempts; n++ {
		if n > 0 {
			delay(n)
		}
		r, again, e := request(c, url, tok, "bytes=0-1")
		if e != nil {
			last = e
			if !again {
				break
			}
			continue
		}
		valid := r.StatusCode == 206 && r.Header.Get("Content-Range") == fmt.Sprintf("bytes 0-1/%d", size) ||
			r.StatusCode == 200 && (r.ContentLength == -1 || r.ContentLength == size)
		var b [2]byte
		_, e = io.ReadFull(r.Body, b[:])
		r.Body.Close()
		if !valid {
			return errors.New("wrong layer response")
		}
		if e != nil {
			last = e
			continue
		}
		if b != [2]byte{31, 139} {
			return errors.New("unexpected layer format")
		}
		fmt.Println("UVS direct layer available")
		return nil
	}
	return last
}

// Continue the same compressed byte stream. The decompressor, per-file
// writers and full SHA-256 state survive a dropped TCP connection.
type layerReader struct {
	c             *http.Client
	url, tok      string
	total, offset int64
	used          int
	body          io.ReadCloser
	last          error
}

func newLayer(c *http.Client, url, tok string, size int64) *layerReader {
	return &layerReader{c: c, url: url, tok: tok, total: size}
}
func (s *layerReader) Close() error {
	if s.body == nil {
		return nil
	}
	e := s.body.Close()
	s.body = nil
	return e
}
func (s *layerReader) reopen() error {
	for s.used < attempts {
		if s.used > 0 {
			delay(s.used)
		}
		s.used++
		span := ""
		if s.offset > 0 {
			span = fmt.Sprintf("bytes=%d-", s.offset)
		}
		r, again, e := request(s.c, s.url, s.tok, span)
		if e != nil {
			s.last = e
			if !again {
				return e
			}
			continue
		}
		length := s.total
		if r.StatusCode == 206 {
			length -= s.offset
			if r.Header.Get("Content-Range") != fmt.Sprintf("bytes %d-%d/%d", s.offset, s.total-1, s.total) {
				r.Body.Close()
				return errors.New("invalid continuation offset")
			}
		}
		if r.ContentLength != -1 && r.ContentLength != length {
			r.Body.Close()
			return errors.New("layer size changed")
		}
		if r.StatusCode == 200 && s.offset > 0 {
			// Some CDNs ignore Range. Discard the already hashed prefix using
			// bounded memory. The final digest still covers every byte exactly once.
			if _, e = io.CopyN(io.Discard, r.Body, s.offset); e != nil {
				r.Body.Close()
				s.last = e
				continue
			}
		}
		s.body = r.Body
		return nil
	}
	return s.last
}
func (s *layerReader) Read(p []byte) (int, error) {
	if len(p) == 0 {
		return 0, nil
	}
	for {
		if s.body == nil {
			if s.offset >= s.total {
				return 0, io.EOF
			}
			if e := s.reopen(); e != nil {
				return 0, e
			}
		}
		n, e := s.body.Read(p)
		s.offset += int64(n)
		if s.offset > s.total {
			return 0, errors.New("oversize layer")
		}
		if e == nil {
			return n, nil
		}
		s.Close()
		if s.offset == s.total && e == io.EOF {
			return n, io.EOF
		}
		if e == io.EOF {
			e = io.ErrUnexpectedEOF
		}
		s.last = e
		if s.used >= attempts || s.offset >= s.total {
			return n, e
		}
		if n > 0 {
			return n, nil
		}
	}
}
