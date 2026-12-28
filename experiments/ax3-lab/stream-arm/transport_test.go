package main

import (
	"errors"
	"io"
	"net/http"
	"strings"
	"testing"
	"time"
)

type mock func(*http.Request) (*http.Response, error)

func (f mock) RoundTrip(r *http.Request) (*http.Response, error) { return f(r) }
func response(code int, content, span string) *http.Response {
	return &http.Response{StatusCode: code, ContentLength: -1, Header: http.Header{"Content-Range": []string{span}}, Body: io.NopCloser(strings.NewReader(content))}
}
func clientFor(t *testing.T, fn mock) *http.Client {
	before := pause
	t.Cleanup(func() { pause = before })
	pause = func(time.Duration) {}
	return &http.Client{Transport: fn}
}
func TestResume(t *testing.T) {
	for _, ranges := range []bool{false, true} {
		hits := 0
		c := clientFor(t, func(r *http.Request) (*http.Response, error) {
			hits++
			if hits == 1 {
				return response(200, "abc", ""), nil
			}
			if r.Header.Get("Range") != "bytes=3-" {
				t.Fatal("wrong offset")
			}
			if ranges {
				return response(206, "def", "bytes 3-5/6"), nil
			}
			return response(200, "abcdef", ""), nil
		})
		b, e := io.ReadAll(newLayer(c, "https://registry-1.docker.io/blob", "token", 6))
		if e != nil || string(b) != "abcdef" || hits != 2 {
			t.Fatal(e, hits, string(b))
		}
	}
}
func TestRetryBudget(t *testing.T) {
	for code, expected := range map[int]int{403: 1, 404: 1, 429: 1, 503: 3, 408: 3, 0: 3} {
		calls := 0
		c := clientFor(t, func(r *http.Request) (*http.Response, error) {
			calls++
			if code == 0 {
				return nil, errors.New("connection dropped")
			}
			return response(code, "", ""), nil
		})
		_, e := io.ReadAll(newLayer(c, "https://registry-1.docker.io/blob?secret=test", "token", 6))
		if e == nil || calls != expected || strings.Contains(e.Error(), "secret") {
			t.Fatal(e, calls, code)
		}
	}
}
func TestWrongOffset(t *testing.T) {
	n := 0
	c := clientFor(t, func(r *http.Request) (*http.Response, error) {
		n++
		if n == 1 {
			return response(200, "ab", ""), nil
		}
		return response(206, "cdef", "bytes 1-4/6"), nil
	})
	if _, e := io.ReadAll(newLayer(c, "https://registry-1.docker.io/blob", "token", 6)); e == nil {
		t.Fatal("offset not checked")
	}
}
func TestProbe(t *testing.T) {
	calls := 0
	c := clientFor(t, func(r *http.Request) (*http.Response, error) {
		calls++
		if r.Header.Get("Range") != "bytes=0-1" {
			t.Fatal("expected layer probe")
		}
		if calls == 1 {
			return response(502, "", ""), nil
		}
		return response(206, "\x1f\x8b", "bytes 0-1/8"), nil
	})
	if e := probeLayer(c, "https://registry-1.docker.io/blob", "token", 8); e != nil || calls != 2 {
		t.Fatal(e, calls)
	}
	if !validVariant("arm", "v7") || validVariant("arm", "v6") || !validVariant("arm64", "") || !validVariant("amd64", "") || !validVariant("386", "") {
		t.Fatal("invalid variant mapping")
	}
}
