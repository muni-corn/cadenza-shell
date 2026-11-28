use std::fs;

use super::read_sysfs_u64;

/// Reports whether any external power supply is online, by scanning
/// `/sys/class/power_supply/`.
///
/// Mains adapters, USB and USB-C supplies all count. Returns `None` when no
/// supply exposes an `online` value, so the caller can tell "unplugged" apart
/// from "can't tell".
pub fn is_power_connected() -> Option<bool> {
    let entries = fs::read_dir("/sys/class/power_supply").ok()?;

    any_online(entries.map(|entry| {
        let path = entry.ok()?.path();
        let read = |file: &str| fs::read_to_string(path.join(file)).unwrap_or_default();

        supply_online(
            read("type").trim(),
            read("scope").trim(),
            read_sysfs_u64(&path, "online"),
        )
    }))
}

/// Interprets one supply's attributes.
///
/// Returns `None` for batteries, peripherals (scope "Device") and supplies
/// without an `online` value, since none of them say anything about the
/// machine's power source. Any nonzero value counts as online, because some
/// USB-C supplies report 2 instead of 1.
fn supply_online(kind: &str, scope: &str, online: Option<u64>) -> Option<bool> {
    if kind.eq_ignore_ascii_case("battery") || scope.eq_ignore_ascii_case("device") {
        return None;
    }

    online.map(|value| value > 0)
}

/// Combines per-supply states: `None` if none of them knew, otherwise whether
/// any is online.
fn any_online(states: impl Iterator<Item = Option<bool>>) -> Option<bool> {
    states
        .flatten()
        .fold(None, |acc, online| Some(acc.unwrap_or(false) || online))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn online_mains_counts() {
        assert_eq!(supply_online("Mains", "", Some(1)), Some(true));
    }

    #[test]
    fn offline_mains_does_not() {
        assert_eq!(supply_online("Mains", "", Some(0)), Some(false));
    }

    #[test]
    fn usb_supply_reporting_two_counts() {
        assert_eq!(supply_online("USB", "System", Some(2)), Some(true));
    }

    #[test]
    fn batteries_are_ignored() {
        assert_eq!(supply_online("Battery", "", Some(1)), None);
    }

    #[test]
    fn peripherals_are_ignored() {
        assert_eq!(supply_online("USB", "Device", Some(1)), None);
    }

    #[test]
    fn supplies_without_online_are_ignored() {
        assert_eq!(supply_online("Mains", "", None), None);
    }

    #[test]
    fn no_supplies_is_unknown() {
        assert_eq!(any_online([None, None].into_iter()), None);
        assert_eq!(any_online(std::iter::empty()), None);
    }

    #[test]
    fn any_online_supply_wins() {
        assert_eq!(
            any_online([Some(false), None, Some(true)].into_iter()),
            Some(true)
        );
        assert_eq!(
            any_online([Some(false), Some(false)].into_iter()),
            Some(false)
        );
    }
}
