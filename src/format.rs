//! Formatierung der Geschwindigkeit mit konstanter Breite, damit die Anzeige nicht zittert.

use crate::config::{Decimals, Unit};

/// Breite des Zahlenteils: "99,9", "999" oder "999,9".
fn number_width(decimals: Decimals) -> usize {
    match decimals {
        Decimals::Auto => 4,
        Decimals::Zero => 3,
        Decimals::One => 5,
    }
}

fn scale(bytes_per_sec: f64, unit: Unit, decimals: Decimals) -> (String, &'static str) {
    let units: [&'static str; 4] = match unit {
        Unit::Bytes => ["B/s", "KB/s", "MB/s", "GB/s"],
        Unit::Bits => ["bps", "Kbps", "Mbps", "Gbps"],
    };
    let mut value = match unit {
        Unit::Bytes => bytes_per_sec,
        Unit::Bits => bytes_per_sec * 8.0,
    };
    if !value.is_finite() || value < 0.0 {
        value = 0.0;
    }
    let mut index = 0;
    loop {
        // Ganze Bytes bzw. Bits brauchen keine Nachkommastelle.
        let places = match decimals {
            _ if index == 0 => 0,
            Decimals::Zero => 0,
            Decimals::One => 1,
            // Zehntel erst ab MB/s: darunter zappelt die Anzeige nur und kostet Rechenzeit.
            Decimals::Auto => usize::from(index > 1 && value < 99.95),
        };
        let factor = 10f64.powi(places as i32);
        // Erst runden, dann entscheiden: 999,96 KB/s wird zu 1,0 MB/s statt 1000,0 KB/s.
        let rounded = (value * factor).round() / factor;
        if rounded < 1000.0 || index == units.len() - 1 {
            return (
                format!("{rounded:.places$}").replace('.', ","),
                units[index],
            );
        }
        value /= 1000.0;
        index += 1;
    }
}

/// Geschwindigkeit mit fester Zeichenzahl, höchstens 10 Zeichen.
pub fn speed(bytes_per_sec: f64, unit: Unit, decimals: Decimals) -> String {
    let (number, suffix) = scale(bytes_per_sec, unit, decimals);
    format!(
        "{number:>width$} {suffix:<4}",
        width = number_width(decimals)
    )
}

/// Datenmenge für den Session-Verbrauch.
pub fn amount(bytes: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut index = 0;
    while index < units.len() - 1 && value >= 999.95 {
        value /= 1000.0;
        index += 1;
    }
    let places = usize::from(index > 0);
    format!("{value:.places$} {}", units[index]).replace('.', ",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_units() {
        assert_eq!(speed(0.0, Unit::Bytes, Decimals::Auto), "   0 B/s ");
        assert_eq!(speed(1_500.0, Unit::Bytes, Decimals::Auto), "   2 KB/s");
        assert_eq!(
            speed(12_340_000.0, Unit::Bytes, Decimals::Auto),
            "12,3 MB/s"
        );
        assert_eq!(
            speed(250_000_000.0, Unit::Bytes, Decimals::Auto),
            " 250 MB/s"
        );
        assert_eq!(speed(1_000_000.0, Unit::Bits, Decimals::Auto), " 8,0 Mbps");
    }

    #[test]
    fn rounding_moves_to_the_next_unit() {
        assert_eq!(speed(999_960.0, Unit::Bytes, Decimals::One), "  1,0 MB/s");
        assert_eq!(speed(999.7, Unit::Bytes, Decimals::Auto), "   1 KB/s");
        assert_eq!(speed(99_960.0, Unit::Bytes, Decimals::Auto), " 100 KB/s");
    }

    #[test]
    fn width_is_constant() {
        for decimals in [Decimals::Auto, Decimals::Zero, Decimals::One] {
            for unit in [Unit::Bytes, Unit::Bits] {
                let expected = number_width(decimals) + 5;
                assert!(expected <= 10);
                let mut value = 0.3;
                while value < 1.0e11 {
                    let text = speed(value, unit, decimals);
                    assert_eq!(text.chars().count(), expected, "{value}: {text:?}");
                    value *= 1.07;
                }
            }
        }
    }

    #[test]
    fn invalid_values_become_zero() {
        assert_eq!(speed(f64::NAN, Unit::Bytes, Decimals::Zero), "  0 B/s ");
        assert_eq!(speed(-5.0, Unit::Bytes, Decimals::Zero), "  0 B/s ");
    }

    #[test]
    fn formats_amounts() {
        assert_eq!(amount(0), "0 B");
        assert_eq!(amount(999_960), "1,0 MB");
        assert_eq!(amount(1_234_000_000), "1,2 GB");
    }
}
