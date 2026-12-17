// Fresh offline QEMU guest with a running panel, dummy eth0 and RouterOS integration off.
// ip addr add 172.31.41.2/32 dev lo
// ip addr add 192.0.2.52/32 dev lo
// ip addr add 192.168.10.11/32 dev lo
// ip addr add 192.168.10.12/32 dev lo
// ip rule add from 192.168.10.0/24 to 203.0.113.154/32 lookup 206 priority 10500
// need('/tmp/subscription-probe' in script and 'ip addr add' in script,'missing init')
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

// Synthetic version of vpn/profiles.rs::tests::document. The only reachable
// server is the fixture resolver on the guest loopback at 192.0.2.52:5353.
func profileDoc() string {
	node := func(tag string, port int) M {
		return M{"tag": tag, "protocol": "vless", "settings": M{"vnext": []M{{"address": "192.0.2.200", "port": port, "users": []M{{"id": "12345678-1234-1234-1234-123456789abc", "encryption": "none"}}}}},
			"streamSettings": M{"network": "raw", "security": "tls", "tlsSettings": M{"serverName": "example.test"}}}
	}
	doc := M{
		"remarks": "QEMU synthetic", "inbounds": []M{{"protocol": "socks", "tag": "in"}},
		"outbounds": []M{node("node-1", 443), node("node-2", 8443), {"tag": "blocked", "protocol": "blackhole"}, {"tag": "direct", "protocol": "freedom"}},
		"routing": M{"domainStrategy": "IPIfNonMatch",
			"balancers": []M{{"tag": "auto", "selector": []string{"node-"}, "fallbackTag": "node-2", "strategy": M{"type": "leastLoad", "settings": M{"expected": 2, "tolerance": 0.34, "maxRTT": "1s", "baselines": []string{"150ms"}, "costs": []M{{"match": "node-2", "value": 2}}}}}},
			"rules":     []M{{"inboundTag": []string{"other"}, "outboundTag": "direct"}, {"domain": []string{"domain:foo.test"}, "outboundTag": "node-1"}, {"port": "22042", "network": "udp", "outboundTag": "blocked"}, {"ip": []string{"geoip:private"}, "outboundTag": "direct"}, {"balancerTag": "auto"}}},
		"dns":              M{"queryStrategy": "UseIPv4", "servers": []M{{"address": "192.0.2.52", "port": 5353}}},
		"burstObservatory": M{"subjectSelector": []string{"node-"}, "pingConfig": M{"sampling": 1, "interval": "1m", "timeout": "300ms", "destination": "https://probe.test/generate_204"}}}
	raw, err := json.Marshal(doc)
	must(err == nil, "fixture marshal %v", err)
	return string(raw)
}
func localDNS() *net.UDPConn {
	s, err := net.ListenUDP("udp4", &net.UDPAddr{IP: net.ParseIP("192.0.2.52"), Port: 5353})
	must(err == nil, "resolver %v", err)
	go func() {
		b := make([]byte, 4096)
		for {
			n, from, err := s.ReadFromUDP(b)
			if err != nil {
				return
			}
			if n < 17 {
				continue
			}
			p := 12
			for p < n && b[p] != 0 {
				p += 1 + int(b[p])
			}
			p += 5
			if p > n {
				continue
			}
			resp := append([]byte(nil), b[:p]...)
			resp[2] = 0x81
			resp[3] = 0x80
			resp[7] = 1
			resp[10] = 0
			resp[11] = 0
			resp = append(resp, 0xc0, 0x0c, 0, 1, 0, 1, 0, 0, 0, 240, 0, 4, 203, 0, 113, 66)
			_, _ = s.WriteToUDP(resp, from)
		}
	}()
	return s
}

// Import through the same parser as a downloaded subscription. "import"
// does not assign a subscription ID. Supply only that link to a synthetic
// provider in the RAM-only guest so immediate subscription settings are tested.
func linkSubscription(name string) {
	const path = "/etc/mihomo/native/active.json"
	const sid = "00000000000000aa"
	data, err := os.ReadFile(path)
	must(err == nil, "read guest fixture %v", err)
	var active M
	must(json.Unmarshal(data, &active) == nil, "decode fixture")
	vpn := active["modules"].(M)["vpn"].(M)
	nodes := vpn["nodes"].([]any)
	must(len(nodes) == 1 && nodes[0].(M)["proxy"].(M)["name"] == name, "unexpected fixture state")
	vpn["subscriptions"].(M)[sid] = M{"client": "mihomo", "profile": "standard", "name": "QEMUProvider", "url": "https://provider.test/sub", "usage_interval": 0}
	nodes[0].(M)["subscription"] = sid
	raw, err := json.Marshal(active)
	must(err == nil, "fixture state encode")
	must(os.WriteFile(path+".fixture", raw, 0600) == nil && os.Rename(path+".fixture", path) == nil, "guest fixture write")
}
func checkNode(profile string, enabled bool) M {
	for _, v := range state()["nodes"].([]any) {
		n := v.(M)
		if n["name"] == profile {
			fmt.Println("profile", profile, "enabled", n["enabled"], "independent", n["independent"], "active", n["active_profile"], "subscription", n["subscription"])
			must(n["enabled"] == enabled && n["independent"] == enabled && n["active_profile"] == false && n["is_balanced"] == true && n["dynamic"] == true, "unexpected profile state %v", n)
			return n
		}
	}
	must(false, "no profile")
	return nil
}
func main() {
	must(strings.HasPrefix(os.Getenv("ARM_RESULT_PREFIX"), "ARM-RESULT-"), "requires disposable QEMU guest")
	s := state()
	must(api(core+"version", nil)["uvpnc-client-dns"] == true, "missing client DNS")
	fmt.Println("global state", s["channel"], s["active"])
	dnsServer := localDNS()
	defer dnsServer.Close()
	op("edit", "vpn", "import", M{"text": profileDoc(), "name": "QEMUProvider", "enabled": false})
	s = state()
	must(len(s["nodes"].([]any)) == 1, "provider import report %v", s["vpn"].(M)["report"])
	first := s["nodes"].([]any)[0].(M)
	name := first["name"].(string)
	must(strings.HasPrefix(name, "profile-"), "not a profile %v", name)
	id := first["scenario_id"].(string)
	checkNode(name, false)
	linkSubscription(name)
	// Trigger the regular API rebuild to pick up the synthetic guest fixture.
	op("edit", "network", "upsert", M{"kind": "rules", "row": M{"id": "deny", "name": "shared fixture", "enabled": true, "target": "REJECT", "condition": M{"kind": "DST-PORT", "value": "22042"}}})
	apply()
	n := checkNode(name, false)
	must(n["subscription"] == "QEMUProvider", "provider link missing")
	fmt.Println("PASS inactive subscription", id)
	route := "SCENARIO:" + id
	subnet := row("subnet", "192.168.10.11/32", route)
	rules(0)
	assign(subnet)
	rules(0)
	apply()
	key := rules(1)
	lookup("192.168.10.11", route)
	checkNode(name, true)
	g := state()["personal"].(M)[id].(M)
	must(fmt.Sprint(g["channels"]) == "[CHANNEL-"+name+"]", "personal group %v", g["channels"])
	ch := api(core+"proxies/CHANNEL-"+name, nil)
	must(ch["now"] == name, "wrong transport %v", ch["now"])
	pool := api(core+"proxies/"+name, nil)
	fmt.Println("Mihomo", pool["type"], pool["all"], "channel", ch["now"])
	must(pool["type"] == "LoadBalance" && len(pool["all"].([]any)) == 2, "expected two load balancer nodes")
	fmt.Println("PASS subscription channel attached, global DIRECT")
	src := "192.168.10.11"
	ans := dns(src, "172.31.41.2:53", "personal.test")
	must(ans.String() == "203.0.113.66", "personal DNS %s", ans)
	second := dns("127.77.0.1", "127.0.0.1:53", "relay.test")
	must(second.Equal(ans), "relay wrong DNS")
	fmt.Println("PASS distinct subscription resolver")
	checkFlow(src, 1, 0)
	checkFlow("192.168.10.12", 1, 1)
	// Changing a personal subscription should be immediate, not global.
	r := op("edit", "scenario", "settings", M{"key": id, "settings": M{"mode": "fake-ip", "upstreams": []string{"1.1.1.1"}, "rules": []M{}, "fallback": "inherit"}})
	must(r["applied"] == true && state()["pending"] == false, "personal edit not immediate: %v", r)
	must(rules(1) == key, "personal branch changed")
	fake := dns(src, "172.31.41.2:53", "personal.test")
	must(fake[0] == 198 && fake[1] == 18, "not a FakeIP")
	must(state()["settings"].(M)["mode"] != "fake-ip", "changed global DNS")
	fmt.Println("PASS isolated subscription DNS change")
	assign([]M{}...)
	apply()
	rules(0)
	checkNode(name, false)
	must(api("http://127.0.0.1:9091/api/lab/status", nil)["mihomo_count"] == float64(1), "unexpected number of cores")
	fmt.Println("PASS SUBSCRIPTION released channel and kept global DIRECT")
}
