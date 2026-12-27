//! The connection in use, its addresses, and VPNs.

use crate::app::{Topic, changed};
use crate::ffi::{Cf, Id, NIL, add_source, array, cfstr, field, items, name, string};
use crate::sys::stats;

#[link(name = "SystemConfiguration", kind = "framework")]
unsafe extern "C" {
    fn SCDynamicStoreCreate(a: Id, name: Id, f: Option<extern "C" fn(Id, Id, Id)>, ctx: Id) -> Id;
    fn SCDynamicStoreSetNotificationKeys(s: Id, keys: Id, patterns: Id) -> u8;
    fn SCDynamicStoreCreateRunLoopSource(a: Id, s: Id, order: isize) -> Id;
    fn SCDynamicStoreCopyValue(s: Id, key: Id) -> Id;
    fn SCPreferencesCreate(a: Id, name: Id, id: Id) -> Id;
    fn SCNetworkServiceCopyAll(p: Id) -> Id;
    fn SCNetworkServiceGetInterface(s: Id) -> Id;
    fn SCNetworkServiceGetName(s: Id) -> Id;
    fn SCNetworkServiceGetServiceID(s: Id) -> Id;
    fn SCNetworkInterfaceGetInterfaceType(i: Id) -> Id;
    fn SCNetworkConnectionCreateWithServiceID(a: Id, id: Id, f: Id, ctx: Id) -> Id;
    fn SCNetworkConnectionGetStatus(c: Id) -> i32;
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// The interface that traffic takes, such as en0 or utun4.
    pub interface: Option<String>,
    pub address: Option<String>,
    pub router: Option<String>,
    pub dns: Vec<String>,
    /// The address of the Wi-Fi interface, whether or not traffic takes it.
    pub wifi: Option<String>,
    pub vpn: Option<String>,
}

pub struct Store(Cf);

impl Store {
    /// Start watching. Changes arrive as `Topic::Net`.
    pub fn watch() -> Option<Store> {
        extern "C" fn heard(_: Id, _: Id, _: Id) {
            changed(Topic::Net);
        }
        unsafe {
            let s = Cf::own(SCDynamicStoreCreate(NIL, name!("rebar"), Some(heard), NIL))?;
            let keys = [cfstr("State:/Network/Global/IPv4"), cfstr("State:/Network/Global/DNS")];
            let patterns = [cfstr("State:/Network/Interface/.*/IPv4")];
            SCDynamicStoreSetNotificationKeys(s.id(), array(&keys.each_ref().map(Cf::id)).id(), array(&patterns.each_ref().map(Cf::id)).id());
            add_source(Cf::own(SCDynamicStoreCreateRunLoopSource(NIL, s.id(), 0))?.id());
            Some(Store(s))
        }
    }
    fn value(&self, key: &str) -> Option<Cf> {
        Cf::own(unsafe { SCDynamicStoreCopyValue(self.0.id(), cfstr(key).id()) })
    }
    fn address(&self, interface: &str) -> Option<String> {
        let v = self.value(&format!("State:/Network/Interface/{interface}/IPv4"))?;
        items(field(v.id(), "Addresses")).first().and_then(|a| string(*a))
    }
    pub fn read(&self, wifi: &str) -> State {
        let global = self.value("State:/Network/Global/IPv4");
        let of = |k: &str| global.as_ref().and_then(|g| string(field(g.id(), k)));
        let interface = of("PrimaryInterface");
        let dns = self.value("State:/Network/Global/DNS");
        State {
            address: interface.as_deref().and_then(|i| self.address(i)),
            router: of("Router"),
            dns: dns.map_or(vec![], |d| items(field(d.id(), "ServerAddresses")).into_iter().filter_map(string).collect()),
            wifi: self.address(wifi),
            vpn: vpn(),
            interface,
        }
    }
}

/// The VPN that is up: one that macOS manages, by its name, or a command-line client.
fn vpn() -> Option<String> {
    if let Some(name) = managed() {
        return Some(name);
    }
    if let Some(pid) = stats::running(&["openconnect"]) {
        return Some(host_of(pid).unwrap_or_else(|| "VPN".into()));
    }
    stats::running(&["openvpn", "wireguard-go"]).map(|_| "VPN".into())
}

fn managed() -> Option<String> {
    unsafe {
        let p = Cf::own(SCPreferencesCreate(NIL, name!("rebar"), NIL))?;
        let all = Cf::own(SCNetworkServiceCopyAll(p.id()))?;
        items(all.id()).into_iter().find_map(|s| {
            let kind = string(SCNetworkInterfaceGetInterfaceType(SCNetworkServiceGetInterface(s)))?;
            if !["PPP", "IPSec", "VPN", "L2TP", "PPTP"].contains(&kind.as_str()) {
                return None;
            }
            let c = Cf::own(SCNetworkConnectionCreateWithServiceID(NIL, SCNetworkServiceGetServiceID(s), NIL, NIL))?;
            (SCNetworkConnectionGetStatus(c.id()) == 2).then(|| string(SCNetworkServiceGetName(s)))?
        })
    }
}

/// vpn.example.edu gives EXAMPLE. Asks `ps`, which may read the arguments of a program that root runs, and
/// happens only when a network changes. The arguments can hold secrets, so only something shaped
/// like a host name is taken out of them.
fn host_of(pid: i32) -> Option<String> {
    let out = std::process::Command::new("/bin/ps").args(["-o", "args=", "-p", &pid.to_string()]).output().ok()?;
    short_host(&String::from_utf8_lossy(&out.stdout))
}

fn short_host(args: &str) -> Option<String> {
    let host = |w: &&str| {
        let ends = [".edu", ".com", ".org", ".net", ".gov"].iter().any(|e| w.ends_with(e));
        ends && w.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-')
    };
    let words = args.split_whitespace().map(|w| w.trim_start_matches("https://").trim_end_matches('/'));
    let h = words.skip(1).find(host)?;
    h.rsplit('.').nth(1).map(str::to_uppercase)
}

#[cfg(test)]
mod tests {
    use super::{Store, short_host};

    /// As with Wi-Fi off: then macOS has no entry for the connection.
    #[test]
    fn no_connection() {
        let s = Store::watch().unwrap();
        assert!(s.value("State:/Network/Global/Rebar").is_none() && s.address("rebar0").is_none());
    }

    #[test]
    fn vpn_names() {
        assert_eq!(short_host("openconnect --user me@home.edu --protocol=gp vpn.campus.edu").as_deref(), Some("CAMPUS"));
        assert_eq!(short_host("openconnect https://vpn.example.com/").as_deref(), Some("EXAMPLE"));
        assert_eq!(short_host("openconnect --passwd-on-stdin 10.0.0.1"), None);
    }
}
