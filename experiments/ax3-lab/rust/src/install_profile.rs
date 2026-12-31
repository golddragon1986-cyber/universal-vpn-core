//! The installed identity is supplied by RouterOS at container start. Neither
//! an imported backup nor a browser request can change the live selectors.
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

const ENV: &str = "UVPNC_INSTALL_PROFILE";
const DEFAULTS: &str = "universal-vpn-core,uvpn-main-veth,uvpn-main-br,uvpn-main,uvpn-main,uvpn-main-lan,uvpn-main-panel";
pub const BAD: &str = "Проверьте имена объектов в профиле установки";
type Checked<T> = Result<T, &'static str>;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub container: String,
    pub veth: String,
    pub bridge: String,
    pub mount: String,
    pub env: String,
    pub lan: String,
    pub user: String,
}

impl Profile {
    pub fn parse(text: &str) -> Checked<Self> {
        let parts: Vec<_> = text.split(',').collect();
        let [container, veth, bridge, mount, env, lan, user] = parts.as_slice() else { return Err(BAD) };
        let row = Self {
            container: container.to_string(), veth: veth.to_string(), bridge: bridge.to_string(),
            mount: mount.to_string(), env: env.to_string(), lan: lan.to_string(), user: user.to_string(),
        };
        row.validate()?;
        Ok(row)
    }

    pub fn fields(&self) -> [&str; 7] {
        [&self.container, &self.veth, &self.bridge, &self.mount, &self.env, &self.lan, &self.user]
    }

    pub fn csv(&self) -> String { self.fields().join(",") }

    pub fn validate(&self) -> Checked<()> {
        for name in self.fields() {
            if !(1..=31).contains(&name.len()) || !name.as_bytes()[0].is_ascii_alphabetic()
                || !name.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
                || name.starts_with("uvpn-guard-") || name.starts_with("uvpn-rc-")
                || matches!(name, "uvpn-main-management" | "uvpn-main-veth-request" | "uvpn-check-ram"
                    | "uvpn-previous" | "uvpn-upgrade" | "none" | "all" | "true" | "false" | "yes" | "no")
            { return Err(BAD); }
        }
        if self.veth == self.bridge || self.user.eq_ignore_ascii_case("admin") { return Err(BAD); }
        Ok(())
    }

    pub fn service_link(&self, name: &str) -> bool { name == self.veth || name == self.bridge }

    // Only expand exact identifiers in trusted, bundled RouterOS templates.
    // A single pass avoids rewriting a user name that equals another default.
    fn bind(&self, template: &str) -> String {
        let mut out = String::with_capacity(template.len());
        let mut start = 0;
        for (i, c) in template.char_indices().chain(std::iter::once((template.len(), '\0'))) {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.') { continue; }
            let word = &template[start..i];
            let prefix = &template[..start];
            let value = match word {
                "universal-vpn-core" if prefix.ends_with("name=\"") || prefix.ends_with("uxService \"") => &self.container,
                "uvpn-main-veth" => &self.veth,
                "uvpn-main-br" => &self.bridge,
                "uvpn-main-lan" => &self.lan,
                "uvpn-main-panel" => &self.user,
                "uvpn-main" if prefix.ends_with("envlists]]!=\"") => &self.env,
                "uvpn-main" if prefix.ends_with("mountlists]]!=\"") || prefix.ends_with("list=\"")
                    || prefix.ends_with("uxGroup \"") => &self.mount,
                "uxGroup" if prefix.ends_with("envlists=$") => {
                    out.pop();
                    out.push('"');
                    out.push_str(&self.env);
                    out.push('"');
                    ""
                }
                _ => word,
            };
            out.push_str(value);
            if i != template.len() { out.push(c); }
            start = i + c.len_utf8();
        }
        out
    }
}

static INSTALLED: OnceLock<Checked<Profile>> = OnceLock::new();
pub fn configured() -> bool { std::env::var_os(ENV).is_some() }
pub fn load() -> Checked<&'static Profile> {
    INSTALLED.get_or_init(|| match std::env::var(ENV) {
        Ok(raw) => Profile::parse(&raw),
        Err(std::env::VarError::NotPresent) => Profile::parse(DEFAULTS),
        Err(_) => Err(BAD),
    }).as_ref().map_err(|e| *e)
}
pub fn current() -> &'static Profile { load().expect("installation identity checked at startup") }
pub fn lan() -> &'static str { &current().lan }
pub fn script(template: &str) -> String { current().bind(template) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_names_and_injection_rejected() {
        let p = Profile::parse(DEFAULTS).unwrap();
        assert_eq!(p.csv(), DEFAULTS);
        for bad in ["", "v,eth", "x$ip", "../a", "foo bar", "foo\";:put 1", "x\n", "a&list=b", "uvpn-guard-ok", "uvpn-rc-test", "1abc", "abcdefghijklmnopqrstuvwxy01234567"] {
            assert!(Profile::parse(&DEFAULTS.replace("uvpn-main-veth", bad)).is_err(), "{bad}");
        }
        assert!(Profile::parse(&DEFAULTS.replace("uvpn-main-veth", "uvpn-main-br")).is_err());
    }
    #[test]
    fn independent_mount_and_env_and_no_recursive_substitution() {
        let p = Profile::parse("uvpn-main-br,eth-v,br-v,files,vars,scope,rest-v").unwrap();
        let body = p.bind(include_str!("router/image_worker.rsc"));
        assert!(body.contains("uxService \"uvpn-main-br\"") && body.contains("uxIface \"eth-v\""));
        assert!(body.contains("uxGroup \"files\"") && body.contains("envlists]]!=\"vars\""));
        assert!(p.bind(include_str!("router/image_registry.rsc")).contains("mountlists=$uxGroup envlists=\"vars\""));
        let probe = p.bind("uvpn-main-veth-change uvpn-main: base x/universal-vpn-core:tag");
        assert_eq!(probe, "uvpn-main-veth-change uvpn-main: base x/universal-vpn-core:tag");
    }
}
