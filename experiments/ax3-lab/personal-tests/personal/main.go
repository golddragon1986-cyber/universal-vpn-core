// Fresh offline QEMU guest with a running panel, dummy eth0 and RouterOS integration off.
// ip addr add 172.31.41.2/32 dev lo
// ip addr add 192.168.10.11/32 dev lo
// ip addr add 192.168.10.12/32 dev lo
// ip rule add from 192.168.10.0/24 to 203.0.113.154/32 lookup 206 priority 10500
// need('/tmp/personal-probe' in script and 'ip addr add' in script,'missing init')
// Runs in the disposable ARM64 guest only. No external servers, profiles or credentials.
package main

import (
	"bytes"
	"encoding/binary"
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
func hits() (int, int) {
	sub, shared := 0, 0
	for _, v := range api(core+"rules", nil)["rules"].([]any) {
		row := v.(M)
		if row["type"] != "SubRules" && row["payload"] != "22042" {
			continue
		}
		count := int(row["extra"].(M)["hitCount"].(float64))
		if row["type"] == "SubRules" {
			sub += count
		} else {
			shared += count
		}
	}
	return sub, shared
}
func packet(src string) {
	c, err := net.DialUDP("udp4", &net.UDPAddr{IP: net.ParseIP(src)}, &net.UDPAddr{IP: net.ParseIP("203.0.113.154"), Port: 22042})
	must(err == nil, "UDP dial %v", err)
	defer c.Close()
	_, err = c.Write([]byte("guest traffic via TUN"))
	must(err == nil, "UDP packet %v", err)
}
func checkFlow(src string, expectedSub, expectedShared int) {
	packet(src)
	for i := 0; i < 30; i++ {
		time.Sleep(90 * time.Millisecond)
		sub, shared := hits()
		if sub == expectedSub && shared == expectedShared {
			fmt.Println("PASS TUN", src, "personal hits", sub, "shared hits", shared)
			return
		}
	}
	sub, shared := hits()
	must(false, "TUN dispatch %s hits %d vs %d shared %d vs %d, rules %v", src, sub, expectedSub, shared, expectedShared, api(core+"rules", nil))
}
func dns(src, dst, name string) net.IP {
	la := &net.UDPAddr{IP: net.ParseIP(src)}
	ra, err := net.ResolveUDPAddr("udp4", dst)
	must(err == nil, "address %v", err)
	c, err := net.DialUDP("udp4", la, ra)
	must(err == nil, "UDP %v", err)
	defer c.Close()
	c.SetDeadline(time.Now().Add(6 * time.Second))
	b := []byte{0x42, 0x24, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0}
	for _, part := range strings.Split(name, ".") {
		b = append(b, byte(len(part)))
		b = append(b, part...)
	}
	b = append(b, 0, 0, 1, 0, 1)
	_, err = c.Write(b)
	must(err == nil, "DNS query %v", err)
	answer := make([]byte, 4096)
	n, err := c.Read(answer)
	must(err == nil && n > len(b) && answer[0] == 0x42 && answer[1] == 0x24 && answer[3]&15 == 0 && answer[7] > 0,
		"DNS %s to %s for %s err=%v n=%d rcode=%v", src, dst, name, err, n, answer[3]&15)
	pos := len(b)
	if answer[pos]&192 == 192 {
		pos += 2
	} else {
		for answer[pos] != 0 {
			pos += int(answer[pos]) + 1
		}
		pos++
	}
	must(n >= pos+14 && binary.BigEndian.Uint16(answer[pos:]) == 1 && binary.BigEndian.Uint16(answer[pos+8:]) == 4, "not an A record")
	ip := net.IP(answer[pos+10 : pos+14])
	fmt.Println("DNS", src, dst, name, ip)
	return ip
}
func groupedTask(owner string, first M) {
	route := "SCENARIO:" + owner + ":DIRECT"
	assign(first, row("second", "192.168.11.0/24", route))
	apply()
	before := rules(2)
	task := M{"owner_scenario": owner, "owner_scope": "personal", "name": "Fixture group", "enabled": true, "interval": 86400,
		"steps": []M{{"id": "change", "template": "channel", "inputs": M{"route": "TRANSIT"}, "next": "", "conditions": []M{}}}}
	op("edit", "automation", "save_task", M{"key": "", "task": task})
	apply()
	initial := state()
	taskKey := ""
	for k, v := range initial["automation"].(M)["tasks"].(M) {
		current := v.(M)
		if current["name"] == "Fixture group" {
			must(taskKey == "" && current["owner_scope"] == "personal" && current["owner_scenario"] == owner, "task binding")
			taskKey = k
		}
	}
	must(taskKey != "", "task not saved")
	start := initial["revision"].(float64)
	must(op("run", "automation", "run_task", M{"key": taskKey})["queued"] == true, "task enqueue")
	done := false
	for i := 0; i < 60; i++ {
		time.Sleep(140 * time.Millisecond)
		s := state()
		report := s["automation"].(M)["runtime"].(M)["latest"].(M)[taskKey]
		if report == nil {
			continue
		}
		trace, _ := report.(M)["trace"].([]any)
		must(len(trace) == 1 && trace[0].(M)["template"] == "channel" && trace[0].(M)["output"].(M)["success"] == true, "group run failed %v", report)
		must(s["revision"] == start+1, "expected one commit, received %v vs %v", s["revision"], start)
		must(fmt.Sprint(s["personal"].(M)[owner].(M)["channels"]) == "[TRANSIT]", "group did not switch")
		done = true
		break
	}
	must(done, "group never ran")
	after := rules(2)
	must(before != after && api(core+"proxies/SELECTOR", nil)["now"] == "DIRECT", "group affected global route")
	lookup("192.168.10.11", "SCENARIO:"+owner+":TRANSIT")
	lookup("192.168.11.11", "SCENARIO:"+owner+":TRANSIT")
	time.Sleep(time.Second)
	must(state()["revision"] == start+1, "duplicate group commit")
	fmt.Println("PASS manual group task, 2 CIDRs, 1 trace step, 1 commit, both DIRECT -> TRANSIT, global selector unchanged")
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
	except := row("except", "192.168.10.12/32", "RULES")
	rules(0)
	assign(subnet)
	rules(0)
	apply()
	key := rules(1)
	lookup("192.168.10.11", route)
	g := state()["personal"].(M)[id].(M)
	must(fmt.Sprint(g["channels"]) == "[DIRECT]", "personal group %v", g["channels"])
	fmt.Println("PASS assignment without changing DIRECT")
	assign(subnet, except)
	apply()
	must(rules(8) == key, "non-deduplicated branch")
	lookup("192.168.10.11", route)
	lookup("192.168.10.12", "RULES")
	fmt.Println("PASS /32 overrides /24")
	assign(except)
	op("discard", "", "", nil)
	must(state()["pending"] == false && rules(8) == key, "discard changed running core")
	fmt.Println("PASS discard")
	op("edit", "scenario", "settings", M{"key": id, "settings": M{"mode": "fake-ip", "upstreams": []string{"1.1.1.1"}, "rules": []M{}, "fallback": "inherit"}})
	op("edit", "network", "upsert", M{"kind": "hosts", "row": M{"id": "local", "name": "local-test.example", "enabled": true, "addresses": []string{"203.0.113.9"}}})
	apply()
	must(rules(8) == key, "unexpected branch after DNS edit")
	personal := dns("192.168.10.11", "172.31.41.2:53", "personal.example")
	must(personal[0] == 198 && personal[1] == 18, "not a FakeIP")
	// No RouterOS means the Rust relay isn't started. Query its Mihomo alias on loopback.
	relay := dns("127.77.0.1", "127.0.0.1:53", "personal.example")
	must(relay.Equal(personal), "relay lost personal DNS view")
	global := dns("192.168.10.12", "172.31.41.2:53", "local-test.example")
	must(global.String() == "203.0.113.9", "global DNS exception")
	fmt.Println("PASS distinct DNS and relay")
	op("edit", "network", "upsert", M{"kind": "rules", "row": M{"id": "deny", "name": "shared fixture", "enabled": true, "target": "REJECT", "condition": M{"kind": "DST-PORT", "value": "22042"}}})
	apply()
	checkFlow("192.168.10.11", 1, 0)
	checkFlow("192.168.10.12", 1, 1)
	groupedTask(id, subnet)
	assign([]M{}...)
	apply()
	rules(0)
	must(state()["personal"] == nil || len(state()["personal"].(M)) == 0, "personal groups remain")
	fmt.Println("PASS PERSONAL reset and global DIRECT")
}
