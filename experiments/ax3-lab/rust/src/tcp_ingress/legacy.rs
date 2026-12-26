//! ARMv7 RouterOS kernels can supply IPv4 iptables but no nftables.
//! No shell, no global flush, no changes to the host firewall or UDP.
use super::{valid_interface, veth, Checked, Command, ERROR, PORT};

const DIR: &str = if crate::components::PC { "/usr/sbin" } else { "/usr/local/lib/uvpnc-iptables" };
const PROTECT: &str = "UVPNC_TCP_IN";
const PREROUTE: &str = "UVPNC_TCP_NAT";

pub(super) fn selected() -> bool {
    std::env::var("UVPNC_TCP_INGRESS").as_deref() == Ok("redirect-legacy")
}

fn ipt(table: &str, op: &str, rule: &str) -> Checked<String> {
    let out = Command::new(format!("{DIR}/xtables-legacy-multi"))
        .env("LD_LIBRARY_PATH", if crate::components::PC { "/usr/lib:/lib" } else { DIR })
        .args(["iptables", "-w", "2", "-t", table, op])
        .args(rule.split_ascii_whitespace())
        .output()
        .map_err(|_| ERROR)?;
    if !out.status.success() {
        eprintln!("UvpnC REDIRECT: iptables {table} {op} failed");
        return Err(ERROR);
    }
    String::from_utf8(out.stdout).map_err(|_| ERROR)
}

struct Plan {
    table: &'static str,
    chain: &'static str,
    hook: &'static str,
    jump: String,
    rules: Vec<String>,
}

fn plans(iface: &str, net: &veth::Network) -> Checked<[Plan; 2]> {
    valid_interface(iface)?;
    let guard = Plan {
        table: "filter",
        chain: PROTECT,
        hook: "INPUT",
        jump: format!("-p tcp -d {} --dport {PORT} -j {PROTECT}", net.ip),
        rules: vec![
            format!("-i {iface} -p tcp -m conntrack --ctstate DNAT -j RETURN"),
            "-j DROP".into(),
        ],
    };
    let mut rules = vec!["-p tcp --dport 53 -j RETURN".to_owned()];
    for subnet in [
        net.network.as_str(),
        "0.0.0.0/8",
        "127.0.0.0/8",
        "169.254.0.0/16",
        "224.0.0.0/3",
    ] {
        rules.push(format!("-d {subnet} -j RETURN"));
    }
    rules.push(format!("-p tcp -j REDIRECT --to-ports {PORT}"));
    let redirect = Plan {
        table: "nat",
        chain: PREROUTE,
        hook: "PREROUTING",
        jump: format!("-i {iface} -p tcp --syn -j {PREROUTE}"),
        rules,
    };
    Ok([guard, redirect])
}

impl Plan {
    fn check(&self) -> Checked<()> {
        let listing = ipt(self.table, "-S", self.chain)?;
        let entries: Vec<_> = listing.lines().filter(|s| s.starts_with("-A ")).collect();
        if entries.len() != self.rules.len()
            || !entries.last().is_some_and(|s| {
                if self.table == "nat" {
                    s.contains("-j REDIRECT ")
                } else {
                    s.ends_with("-j DROP")
                }
            })
        {
            return Err(ERROR);
        }
        for rule in &self.rules {
            ipt(self.table, "-C", &format!("{} {rule}", self.chain))?;
        }
        let hooks = ipt(self.table, "-S", self.hook)?;
        if !hooks
            .lines()
            .find(|line| line.starts_with("-A "))
            .is_some_and(|line| line.ends_with(self.chain))
            || hooks.lines().filter(|l| l.ends_with(self.chain)).count() != 1
        {
            return Err(ERROR);
        }
        ipt(self.table, "-C", &format!("{} {}", self.hook, self.jump))?;
        Ok(())
    }
    fn install(&self) -> Checked<()> {
        if ipt(self.table, "-S", "")?
            .lines()
            .any(|l| l == format!("-N {}", self.chain))
        {
            return self.check();
        }
        ipt(self.table, "-N", self.chain)?;
        let mut count = 0;
        let mut hooked = false;
        let result = (|| {
            for rule in &self.rules {
                ipt(self.table, "-A", &format!("{} {rule}", self.chain))?;
                count += 1;
            }
            ipt(self.table, "-I", &format!("{} 1 {}", self.hook, self.jump))?;
            hooked = true;
            self.check()
        })();
        if result.is_err() {
            if hooked {
                let _ = ipt(self.table, "-D", &format!("{} {}", self.hook, self.jump));
            }
            for rule in self.rules[..count].iter().rev() {
                let _ = ipt(self.table, "-D", &format!("{} {rule}", self.chain));
            }
            let _ = ipt(self.table, "-X", self.chain);
        }
        result
    }
}

pub(super) fn install(iface: &str, net: &veth::Network) -> Checked<()> {
    for plan in plans(iface, net)? {
        plan.install()?;
    }
    Ok(())
}
pub(super) fn verify(iface: &str, net: &veth::Network) -> Checked<()> {
    for plan in plans(iface, net)? {
        plan.check()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tcp_only_after_guard_and_dns_exclusion() {
        let net = veth::default_network();
        let [guard, nat] = plans("uvpn-main-veth", net).unwrap();
        assert_eq!(guard.hook, "INPUT");
        assert!(guard.jump.contains("-p tcp -d 172.31.41.2 --dport 19077"));
        assert!(guard.rules[0].contains("--ctstate DNAT"));
        assert_eq!(guard.rules[1], "-j DROP");
        assert!(nat.jump.contains("-i uvpn-main-veth -p tcp --syn"));
        assert_eq!(nat.rules[0], "-p tcp --dport 53 -j RETURN");
        assert!(nat
            .rules
            .contains(&"-d 172.31.41.0/24 -j RETURN".to_string()));
        assert_eq!(
            nat.rules.last().unwrap(),
            "-p tcp -j REDIRECT --to-ports 19077"
        );
        assert!(plans("invalid --jump", net).is_err());
    }
}
