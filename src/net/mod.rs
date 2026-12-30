//! Liest Schnittstellen und Zählerstände des Betriebssystems, ohne erhöhte Rechte.

#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod platform;

pub use platform::{addresses, friendly_names, interfaces};

#[derive(Clone, Debug)]
pub struct Interface {
    /// Stabile Kennung für die Config: BSD-Name (macOS) bzw. GUID (Windows).
    pub id: String,
    pub name: String,
    pub physical: bool,
    pub loopback: bool,
    pub up: bool,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}
