// Runs in the disposable ARM64 guest only. No external servers, profiles or credentials.
// Guest network setup and expected results are in ../../DIAGNOSTICS.md.
package main

import (
	"bufio"
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"net"
	"net/http"
	"os"
	"strings"
	"time"
)

type M = map[string]any

const panel = "http://127.0.0.1:9091/api/native/"
const core = "http://127.0.0.1:9090/"
const base = "0000000000000000"

var client = &http.Client{Timeout: 24 * time.Second}

func must(ok bool, f string, args ...any) {
	if !ok {
		fmt.Printf("FAILED "+f+"\n", args...)
		os.Exit(1)
	}
}
func api(url string, payload M) M {
	var resp *http.Response
	var err error
	if payload == nil {
		resp, err = client.Get(url)
	} else {
		buf, _ := json.Marshal(payload)
		resp, err = client.Post(url, "application/json", bytes.NewReader(buf))
	}
	must(err == nil, "request %s: %v", url, err)
	defer resp.Body.Close()
	raw, err := io.ReadAll(io.LimitReader(resp.Body, 4<<20))
	must(err == nil, "response %s %v", url, err)
	var m M
	err = json.Unmarshal(raw, &m)
	must(err == nil && resp.StatusCode == 200 && m["ok"] != false, "request %s status=%d err=%v message=%v error=%v", url, resp.StatusCode, err, m["message"], m["error"])
	return m
}
func state() M {
	s := api(panel+"status", nil)
	must(s["channel"] == "DIRECT" && s["active"] == base && s["router_configured"] == false, "unexpected global state %v %v %v", s["channel"], s["active"], s["router_configured"])
	return s
}
func op(path, module, action string, args M) M {
	s := state()
	b := M{"id": s["active"], "revision": s["revision"]}
	if module != "" {
		b["module"], b["action"], b["args"] = module, action, args
	}
	fmt.Println("API", path, module, action, "revision", s["revision"])
	return api(panel+path, b)
}
func row(id, ip, route string) M {
	return M{"id": id, "name": "fixture " + id, "enabled": true, "address": ip, "list": "", "route": route}
}
func assign(rows ...M) {
	op("edit", "network", "replace", M{"kind": "clients", "rows": rows})
}
func apply() {
	must(state()["pending"] == true, "expected draft")
	op("apply", "", "", nil)
	must(state()["pending"] == false, "pending after apply")
	must(api(core+"proxies/SELECTOR", nil)["now"] == "DIRECT", "Mihomo global selector changed")
}
func rules(count int) string {
	r := api(core+"rules", nil)["rules"].([]any)
	n := 0
	key := ""
	for i, v := range r {
		row := v.(M)
		if row["type"] != "SubRules" {
			continue
		}
		name := row["proxy"].(string)
		must(strings.HasPrefix(name, "uvpn-") && (key == "" || key == name), "unexpected dispatcher %s", name)
		must(i+1 < len(r) && r[i+1].(M)["proxy"] == "REJECT", "missing client guard")
		n++
		key = name
	}
	must(n == count, "expected %d dispatcher(s), actual %d %v", count, n, r)
	fmt.Println("Mihomo /rules source dispatchers", n, key)
	return key
}
func lookup(ip, route string) {
	m := op("run", "network", "lookup", M{"address": ip})
	c, ok := m["client"].(M)
	must(ok && c["route"] == route, "lookup %s %v", ip, m["client"])
}
func main() {
	s := state()
	ver := api(core+"version", nil)
	must(ver["uvpnc-client-dns"] == true, "missing client DNS feature")
	fmt.Println("Version", s["version"], "Mihomo", ver["version"], "uvpnc-client-dns", ver["uvpnc-client-dns"])
	id := ""
	for _, v := range s["scenarios"].([]any) {
		m := v.(M)
		if m["kind"] == "all" && m["builtin"] == true {
			id = m["id"].(string)
		}
	}
	must(id != "", "no all scenario")
	route := "SCENARIO:" + id + ":DIRECT"
	subnet := row("subnet", "192.168.10.0/24", route)
	assign(subnet, row("common", "192.168.11.0/24", "RULES"))
	// Shared rejects must be visible as alternatives when no client is
	// specified, but the personal subnet must bypass both of them.
	for _, cond := range []M{{"kind": "DST-PORT", "value": port}, {"kind": "DOMAIN", "value": host}} {
		id := "deny-" + strings.ToLower(cond["kind"].(string))
		op("edit", "network", "upsert", M{"kind": "rules", "row": M{"id": id, "name": id, "enabled": true, "target": "REJECT", "condition": cond}})
	}
	apply()
	key := rules(1)
	lookup(src, route)
	diagnostics(id, key)
}

const (
	src  = "192.168.10.11"
	dst  = "203.0.113.154"
	port = "22042"
	host = "echo.example.test"
)

// Keep both sessions open after verifying real bidirectional payloads.
func transport(network string) (net.Conn, net.Listener) {
	addr := net.JoinHostPort(dst, port)
	var lt net.Listener
	var pc net.PacketConn
	var local net.Addr
	var err error
	if network == "tcp" {
		lt, err = net.Listen("tcp4", addr)
		local = &net.TCPAddr{IP: net.ParseIP(src)}
	} else {
		pc, err = net.ListenPacket("udp4", addr)
		local = &net.UDPAddr{IP: net.ParseIP(src)}
	}
	must(err == nil, "listen %s %v", network, err)
	deadline := time.Now().Add(20 * time.Second)
	probe := []byte("diagnostics-" + network)
	go func() {
		b := make([]byte, len(probe))
		if lt != nil {
			c, e := lt.Accept()
			must(e == nil, "accept %v", e)
			defer c.Close()
			c.SetDeadline(deadline)
			_, e = io.ReadFull(c, b)
			must(e == nil, "read TCP %v", e)
			_, e = c.Write(b)
			must(e == nil, "write TCP %v", e)
			io.Copy(io.Discard, c)
		} else {
			defer pc.Close()
			pc.SetDeadline(deadline)
			n, a, e := pc.ReadFrom(b)
			must(e == nil, "read UDP %v", e)
			_, e = pc.WriteTo(b[:n], a)
			must(e == nil, "write UDP %v", e)
		}
	}()
	d := net.Dialer{LocalAddr: local, Deadline: deadline}
	c, err := d.Dial(network+"4", addr)
	must(err == nil, "dial %s %v", network, err)
	c.SetDeadline(deadline)
	_, err = c.Write(probe)
	must(err == nil, "send %s %v", network, err)
	b := make([]byte, len(probe))
	_, err = io.ReadFull(c, b)
	must(err == nil && bytes.Equal(b, probe), "echo %s %v", network, err)
	fmt.Println("PASS echo", network, c.LocalAddr(), "to", c.RemoteAddr())
	return c, lt
}

func counters() string {
	r := api(core+"rules", nil)["rules"].([]any)
	stats := api(core+"connections", nil)
	summary := M{"upload": stats["uploadTotal"], "download": stats["downloadTotal"], "protocols": stats["protocols"]}
	hits := 0
	for i, raw := range r {
		row := raw.(M)
		e := row["extra"].(M)
		summary[fmt.Sprint(i+1)] = []any{e["hitCount"], e["missCount"]}
		if row["type"] == "SubRules" {
			hits += int(e["hitCount"].(float64))
		}
	}
	must(hits == 2, "two real connections should produce two sub-rule hits, got %d", hits)
	b, _ := json.Marshal(summary)
	return string(b)
}

func samePath(a, b []any) {
	must(len(a) == len(b), "path length %v vs %v", a, b)
	for i := range a {
		for _, k := range []string{"table", "index", "kind", "payload", "target"} {
			must(a[i].(M)[k] == b[i].(M)[k], "step %d %s mismatch %v vs %v", i, k, a, b)
		}
	}
}

func checkFlow(network, id, key string, c net.Conn, rows []any) []any {
	_, sport, e := net.SplitHostPort(c.LocalAddr().String())
	must(e == nil, "socket %v", e)
	var session M
	for _, v := range api(core+"connections", nil)["connections"].([]any) {
		row := v.(M)
		m := row["metadata"].(M)
		if m["network"] == network && m["sourceIP"] == src && fmt.Sprint(m["sourcePort"]) == sport {
			must(m["type"] == "Tun" && m["destinationIP"] == dst && fmt.Sprint(m["destinationPort"]) == port, "wrong real session")
			session = row
		}
	}
	must(session != nil, "no live %s session", network)
	path, _ := session["uvpncPath"].([]any)
	must(len(path) == 2, "actual %s path %v", network, path)
	a, b := path[0].(M), path[1].(M)
	must(a["kind"] == "SubRules" && a["table"] == "" && a["target"] == key && a["index"].(float64) >= 1 &&
		a["scenarioId"] == id && a["payload"] == "(SRC-IP-CIDR,192.168.10.0/24)", "actual root %v", a)
	must(b["kind"] == "Match" && b["table"] == key && b["target"] == "DIRECT" && b["index"].(float64) >= 1 &&
		b["scenarioId"] == id, "actual inner %v", b)
	for _, v := range rows {
		f := v.(M)
		if f["id"] != session["id"] {
			continue
		}
		must(f["source"] == src && fmt.Sprint(f["source_port"]) == sport && f["ip"] == dst &&
			fmt.Sprint(f["port"]) == port && strings.EqualFold(fmt.Sprint(f["network"]), network), "wrong monitor data %v", f)
		must(fmt.Sprint(f["chain"]) == "[DIRECT]" && f["path_truncated"] != true, "bad live chain %v", f)
		visible, _ := f["path"].([]any)
		samePath(path, visible)
		sc, _ := visible[0].(M)["scenario"].(string)
		must(sc != "" && visible[1].(M)["scenario"] == sc && f["scenario"] == sc, "missing personal scenario %v", f)
		fmt.Printf("PASS active %s %s:%s -> %s:%s | #%v %v %v -> %v #%v %v -> %v | scenario=%s\n",
			network, src, sport, dst, port, a["index"], a["kind"], a["payload"], key, b["index"], b["kind"], f["chain"], sc)
		return visible
	}
	must(false, "monitor missing %s, rows=%v", network, rows)
	return nil
}

func trace(args M) []any {
	res := op("run", "diagnostics", "trace", args)
	steps, _ := res["steps"].([]any)
	must(res["truncated"] != true && len(steps) > 0, "no complete trace for %v", args)
	return steps
}

func checkTrace(network string, path []any) {
	steps := trace(M{"client": src, "destination": dst, "port": port, "network": network})
	var selected []any
	for _, v := range steps {
		step := v.(M)
		if step["state"] == "match" || step["state"] == "branch" {
			selected = append(selected, v)
		}
	}
	samePath(path, selected)
	for i, v := range selected {
		must(v.(M)["scenario"] == path[i].(M)["scenario"], "scenario mismatch in trace %v vs live %v", selected, path)
	}
	must(selected[0].(M)["state"] == "branch" && selected[1].(M)["state"] == "match", "unexpected verdict %v", selected)
	fmt.Println("PASS full trace equals live", network, "path (SubRules -> Match -> DIRECT)")
}

func checkCommon() {
	steps := trace(M{"client": "192.168.11.11", "destination": dst, "port": port, "network": "tcp"})
	var match M
	for _, v := range steps {
		r := v.(M)
		must(r["state"] != "branch", "common source entered personal branch %v", r)
		if r["state"] == "match" {
			match = r
		}
	}
	must(match["kind"] == "DstPort" && match["payload"] == port && match["target"] == "REJECT", "wrong shared rule %v", steps)
	fmt.Println("PASS same destination from common /24 -> DstPort", port, "-> REJECT")
}

func checkPartial(args M, payload string) {
	steps := trace(args)
	var branch, personal, shared bool
	for _, v := range steps {
		r := v.(M)
		must(r["state"] != "match", "invented exact answer for %v: %v", args, r)
		if !strings.Contains(fmt.Sprint(r["missing"]), "client") {
			continue
		}
		if r["kind"] == "SubRules" && r["state"] == "branch" {
			branch = true
		}
		if r["state"] != "possible" {
			continue
		}
		if r["table"] != "" && r["target"] == "DIRECT" {
			personal = true
		}
		if r["table"] == "" && r["target"] == "REJECT" && r["payload"] == payload {
			shared = true
		}
	}
	must(branch && personal && shared, "missing alternatives for %v: %v", args, steps)
	fmt.Println("PASS partial", args, "personal DIRECT and shared REJECT both possible, client unspecified")
}

func diagnostics(id, key string) {
	c, lt := transport("tcp")
	defer c.Close()
	defer lt.Close()
	u, _ := transport("udp")
	defer u.Close()
	before := counters()
	revision := state()["revision"]
	snapshot := op("run", "diagnostics", "connections", M{})
	rows, _ := snapshot["rows"].([]any)
	must(len(rows) == 2, "expected two monitor rows %v", snapshot)
	tcp := checkFlow("tcp", id, key, c, rows)
	udp := checkFlow("udp", id, key, u, rows)
	checkTrace("tcp", tcp)
	checkTrace("udp", udp)
	checkCommon()
	checkPartial(M{"destination": dst, "port": port, "network": "tcp"}, port)
	checkPartial(M{"port": port}, port)
	checkPartial(M{"destination": host}, host)
	after := counters()
	must(before == after && state()["revision"] == revision, "diagnostics changed counts or revision %s -> %s", before, after)
	checkStream(c, rows)
	fmt.Println("PASS DIAGNOSTICS unchanged rule hits/misses, traffic and revision", revision, before)
}

// Verify the browser's SSE feed, including retirement of a closed session.
func checkStream(c net.Conn, rows []any) {
	want := map[string]M{}
	for _, v := range rows {
		r := v.(M)
		want[r["id"].(string)] = r
	}
	resp, err := client.Get(panel + "stream?tab=diagnostics&monitor=1")
	must(err == nil, "monitor stream %v", err)
	defer resp.Body.Close()
	must(resp.StatusCode == 200 && strings.HasPrefix(resp.Header.Get("Content-Type"), "text/event-stream"), "SSE status %d", resp.StatusCode)
	scanner := bufio.NewScanner(resp.Body)
	scanner.Buffer(nil, 1<<20)
	closed := false
	for scanner.Scan() {
		data, ok := strings.CutPrefix(scanner.Text(), "data:")
		if !ok {
			continue
		}
		var frame M
		err = json.Unmarshal([]byte(data), &frame)
		must(err == nil, "SSE JSON %v", err)
		snapshot, ok := frame["monitor"].(M)
		if !ok {
			continue
		}
		connected, _ := snapshot["rows"].([]any)
		seen := map[string]bool{}
		for _, raw := range connected {
			r := raw.(M)
			id := r["id"].(string)
			must(want[id] != nil, "unexpected stream session %s", id)
			samePath(want[id]["path"].([]any), r["path"].([]any))
			seen[strings.ToLower(r["network"].(string))] = true
		}
		must(seen["udp"], "UDP missing in SSE snapshot %v", snapshot)
		if !closed {
			must(seen["tcp"], "TCP missing in first SSE snapshot")
			must(c.Close() == nil, "close TCP")
			closed = true
		} else if !seen["tcp"] {
			fmt.Println("PASS monitor SSE two live paths -> closed TCP removed, UDP still active")
			return
		}
	}
	must(false, "monitor SSE ended early: %v", scanner.Err())
}
