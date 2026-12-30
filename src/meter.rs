//! Berechnet aus kumulierten Zählerständen Bytes pro Sekunde und Session-Verbrauch.

use crate::net::Interface;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rates {
    pub down: f64,
    pub up: f64,
}

#[derive(Default)]
pub struct Meter {
    previous: HashMap<String, (u64, u64)>,
    pub session_down: u64,
    pub session_up: u64,
}

/// Gehört die Schnittstelle zur Auswahl? Ohne Auswahl zählen alle physischen Adapter.
pub fn is_selected(interface: &Interface, adapter: Option<&str>) -> bool {
    match adapter {
        Some(id) => interface.id == id,
        None => interface.physical,
    }
}

fn delta(previous: u64, current: u64) -> u64 {
    const WRAP: u64 = 1 << 32;
    if current >= previous {
        return current - previous;
    }
    // macOS kann Zähler auf 32 Bit begrenzen. Nur ein kurzer Sprung über die Grenze gilt
    // als Überlauf, alles andere als zurückgesetzter Zähler.
    if previous < WRAP {
        let wrapped = current + WRAP - previous;
        if wrapped < 1 << 30 {
            return wrapped;
        }
    }
    0
}

impl Meter {
    pub fn update(
        &mut self,
        interfaces: &[Interface],
        adapter: Option<&str>,
        seconds: f64,
    ) -> Rates {
        let (mut down, mut up) = (0, 0);
        for interface in interfaces {
            let now = (interface.rx_bytes, interface.tx_bytes);
            // Immer alle Stände merken, damit ein Adapterwechsel keinen Ausschlag erzeugt.
            let before = self.previous.insert(interface.id.clone(), now);
            if let (Some(before), true) = (before, is_selected(interface, adapter)) {
                down += delta(before.0, now.0);
                up += delta(before.1, now.1);
            }
        }
        self.session_down += down;
        self.session_up += up;
        if seconds <= 0.0 {
            return Rates::default();
        }
        Rates {
            down: down as f64 / seconds,
            up: up as f64 / seconds,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn interface(id: &str, physical: bool, rx: u64, tx: u64) -> Interface {
        Interface {
            id: id.into(),
            name: id.into(),
            physical,
            loopback: false,
            up: true,
            rx_bytes: rx,
            tx_bytes: tx,
        }
    }

    #[test]
    fn first_sample_is_zero_then_physical_adapters_are_summed() {
        let mut meter = Meter::default();
        let first = [
            interface("en0", true, 1000, 100),
            interface("utun0", false, 500, 50),
        ];
        assert_eq!(meter.update(&first, None, 1.0), Rates::default());
        let second = [
            interface("en0", true, 3000, 300),
            interface("utun0", false, 9500, 950),
            interface("en5", true, 70_000, 70_000),
        ];
        assert_eq!(
            meter.update(&second, None, 2.0),
            Rates {
                down: 1000.0,
                up: 100.0
            }
        );
        assert_eq!((meter.session_down, meter.session_up), (2000, 200));
    }

    #[test]
    fn manual_selection_counts_only_that_adapter() {
        let mut meter = Meter::default();
        meter.update(
            &[
                interface("en0", true, 0, 0),
                interface("utun0", false, 0, 0),
            ],
            None,
            1.0,
        );
        let next = [
            interface("en0", true, 100, 100),
            interface("utun0", false, 40, 4),
        ];
        assert_eq!(
            meter.update(&next, Some("utun0"), 1.0),
            Rates {
                down: 40.0,
                up: 4.0
            }
        );
    }

    #[test]
    fn wrap_and_reset() {
        assert_eq!(delta(u32::MAX as u64 - 9, 90), 100);
        assert_eq!(delta(2_000_000_000, 10), 0);
        assert_eq!(delta(1 << 40, 10), 0);
    }
}
