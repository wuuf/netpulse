//! Zustand der Anwendung, den beide Oberflächen (macOS und Windows) anzeigen.

use crate::config::{Config, Decimals, TextColor, Unit, INTERVALS_MS};
use crate::format;
use crate::meter::{is_selected, Meter, Rates};
use crate::net::{self, Interface};
use std::collections::HashMap;
use std::io;
use std::time::{Duration, Instant};

/// Einstellungen mit fester Auswahlliste, in der Reihenfolge des Einstellungsfensters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Interval,
    Unit,
    Decimals,
    Adapter,
    Layout,
    TextColor,
}

impl Setting {
    pub const ALL: [Setting; 6] = [
        Setting::Interval,
        Setting::Unit,
        Setting::Decimals,
        Setting::Adapter,
        Setting::Layout,
        Setting::TextColor,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Setting::Interval => "Aktualisierung:",
            Setting::Unit => "Einheit:",
            Setting::Decimals => "Nachkommastellen:",
            Setting::Adapter => "Adapter:",
            Setting::Layout => "Layout:",
            Setting::TextColor => "Schriftfarbe:",
        }
    }
}

const UNITS: [Unit; 2] = [Unit::Bytes, Unit::Bits];
const DECIMALS: [Decimals; 3] = [Decimals::Auto, Decimals::Zero, Decimals::One];
const COLORS: [TextColor; 3] = [TextColor::System, TextColor::Light, TextColor::Dark];

pub struct App {
    pub config: Config,
    meter: Meter,
    rates: Rates,
    interfaces: Vec<Interface>,
    names: HashMap<String, String>,
    addresses: HashMap<String, Vec<String>>,
    last: Instant,
}

impl App {
    pub fn new(config: Config) -> Self {
        let mut app = Self {
            config,
            meter: Meter::default(),
            rates: Rates::default(),
            interfaces: Vec::new(),
            names: HashMap::new(),
            addresses: HashMap::new(),
            last: Instant::now(),
        };
        app.tick();
        app
    }

    pub fn interval(&self) -> Duration {
        Duration::from_millis(self.config.interval_ms)
    }

    /// Neue Messung. Schlägt das Auslesen fehl, zeigt die Anzeige 0 statt alter Werte.
    pub fn tick(&mut self) {
        let now = Instant::now();
        let seconds = (now - self.last).as_secs_f64();
        match net::interfaces() {
            Ok(interfaces) => {
                self.interfaces = interfaces;
                let adapter = self.config.adapter.as_deref();
                self.rates = self.meter.update(&self.interfaces, adapter, seconds);
                self.last = now;
            }
            Err(_) => self.rates = Rates::default(),
        }
    }

    /// Lädt Namen und IP-Adressen. Nur vor dem Öffnen von Menü oder Einstellungen nötig.
    pub fn refresh_details(&mut self) {
        self.names = net::friendly_names();
        self.addresses = net::addresses();
    }

    /// Eine oder zwei Zeilen für die Leiste, je Messung gleich breit.
    pub fn lines(&self) -> Vec<String> {
        let part = |symbol: &str, rate: f64| {
            let speed = format::speed(rate, self.config.unit, self.config.decimals);
            if self.config.show_symbols {
                format!("{symbol} {speed}")
            } else {
                speed
            }
        };
        let (down, up) = (part("↓", self.rates.down), part("↑", self.rates.up));
        if self.config.two_lines {
            vec![down, up]
        } else {
            vec![format!("{down}  {}", up.trim_end())]
        }
    }

    pub fn summary(&self) -> String {
        let speed = |rate| {
            let text = format::speed(rate, self.config.unit, self.config.decimals);
            text.trim().to_owned()
        };
        format!(
            "Download {}, Upload {}",
            speed(self.rates.down),
            speed(self.rates.up)
        )
    }

    fn display_name(&self, interface: &Interface) -> String {
        match self.names.get(&interface.id) {
            Some(name) if name.contains(&interface.id) => name.clone(),
            Some(name) => format!("{name} ({})", interface.id),
            None => interface.name.clone(),
        }
    }

    /// Detailzeilen für das Kontextmenü.
    pub fn details(&self) -> Vec<String> {
        let adapter = self.config.adapter.as_deref();
        let mut lines: Vec<String> = self
            .interfaces
            .iter()
            .filter(|i| is_selected(i, adapter) && i.up)
            .filter_map(|i| Some((i, self.addresses.get(&i.id)?)))
            .map(|(i, addresses)| format!("{}: {}", self.display_name(i), addresses.join(", ")))
            .collect();
        if lines.is_empty() {
            lines.push("Keine Schnittstelle mit IPv4-Adresse".into());
        }
        lines.push(format!(
            "Seit Start: ↓ {}  ↑ {}",
            format::amount(self.meter.session_down),
            format::amount(self.meter.session_up)
        ));
        lines
    }

    /// Wählbare Adapter: physische, solche mit Adresse (z. B. VPN) und der gespeicherte.
    pub fn adapters(&self) -> Vec<(Option<String>, String)> {
        let saved = self.config.adapter.as_deref();
        let mut list = vec![(None, "Automatisch (alle physischen)".to_owned())];
        list.extend(
            self.interfaces
                .iter()
                .filter(|i| !i.loopback)
                .filter(|i| {
                    i.physical || self.addresses.contains_key(&i.id) || saved == Some(&i.id)
                })
                .map(|i| (Some(i.id.clone()), self.display_name(i))),
        );
        if let Some(id) = saved {
            if !self.interfaces.iter().any(|i| i.id == id) {
                list.push((Some(id.to_owned()), format!("{id} (nicht verbunden)")));
            }
        }
        list
    }

    /// Beschriftungen und Index der aktuellen Auswahl. `adapters` stammt aus [`Self::adapters`].
    pub fn options(
        &self,
        setting: Setting,
        adapters: &[(Option<String>, String)],
    ) -> (Vec<String>, usize) {
        let c = &self.config;
        let texts = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let (labels, index) = match setting {
            Setting::Interval => (
                texts(&["0,5 Sekunden", "1 Sekunde", "2 Sekunden", "5 Sekunden"]),
                INTERVALS_MS.iter().position(|v| *v == c.interval_ms),
            ),
            Setting::Unit => (
                texts(&["Bytes pro Sekunde (MB/s)", "Bits pro Sekunde (Mbps)"]),
                UNITS.iter().position(|v| *v == c.unit),
            ),
            Setting::Decimals => (
                texts(&["Automatisch", "Keine", "Immer eine"]),
                DECIMALS.iter().position(|v| *v == c.decimals),
            ),
            Setting::Adapter => (
                adapters.iter().map(|(_, label)| label.clone()).collect(),
                adapters.iter().position(|(id, _)| *id == c.adapter),
            ),
            Setting::Layout => (
                texts(&["Zweizeilig", "Einzeilig"]),
                Some(usize::from(!c.two_lines)),
            ),
            Setting::TextColor => (
                texts(&["Wie System", "Hell", "Dunkel"]),
                COLORS.iter().position(|v| *v == c.text_color),
            ),
        };
        (labels, index.unwrap_or(0))
    }

    /// Übernimmt eine Auswahl sofort und speichert sie.
    pub fn choose(
        &mut self,
        setting: Setting,
        index: usize,
        adapters: &[(Option<String>, String)],
    ) -> io::Result<()> {
        let c = &mut self.config;
        match setting {
            Setting::Interval => c.interval_ms = *INTERVALS_MS.get(index).unwrap_or(&1000),
            Setting::Unit => c.unit = *UNITS.get(index).unwrap_or(&Unit::Bytes),
            Setting::Decimals => c.decimals = *DECIMALS.get(index).unwrap_or(&Decimals::Auto),
            Setting::Adapter => {
                c.adapter = adapters.get(index).and_then(|(id, _)| id.clone());
                self.rates = Rates::default();
            }
            Setting::Layout => c.two_lines = index == 0,
            Setting::TextColor => c.text_color = *COLORS.get(index).unwrap_or(&TextColor::System),
        }
        self.config.save()
    }

    pub fn set_show_symbols(&mut self, show: bool) -> io::Result<()> {
        self.config.show_symbols = show;
        self.config.save()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_follow_the_layout() {
        let mut app = App::new(Config::default());
        app.rates = Rates {
            down: 1_500_000.0,
            up: 20.0,
        };
        assert_eq!(app.lines(), ["↓  1,5 MB/s", "↑   20 B/s "]);
        assert!(app.lines().iter().all(|l| l.chars().count() <= 12));
        app.config.two_lines = false;
        app.config.show_symbols = false;
        assert_eq!(app.lines(), [" 1,5 MB/s    20 B/s"]);
    }

    #[test]
    fn missing_saved_adapter_stays_selectable() {
        let app = App::new(Config {
            adapter: Some("en99".into()),
            ..Config::default()
        });
        let adapters = app.adapters();
        let (labels, index) = app.options(Setting::Adapter, &adapters);
        assert_eq!(labels[index], "en99 (nicht verbunden)");
    }
}
