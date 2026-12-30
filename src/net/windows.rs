use super::Interface;
use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::{io, ptr, slice};
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_SUCCESS};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    ConvertInterfaceLuidToGuid, FreeMibTable, GetAdaptersAddresses, GetIfTable2,
    GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
    IF_TYPE_SOFTWARE_LOOPBACK, IP_ADAPTER_ADDRESSES_LH, MIB_IF_TABLE2,
};
use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};

// Bits aus MIB_IF_ROW2.InterfaceAndOperStatusFlags.
const HARDWARE_INTERFACE: u8 = 1;
const FILTER_INTERFACE: u8 = 1 << 1;

fn wide(text: &[u16]) -> String {
    let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    String::from_utf16_lossy(&text[..end])
}

fn guid(g: &GUID) -> String {
    let tail: String = g.data4.iter().map(|b| format!("{b:02x}")).collect();
    format!("{:08x}-{:04x}-{:04x}-{tail}", g.data1, g.data2, g.data3)
}

pub fn interfaces() -> io::Result<Vec<Interface>> {
    let mut table: *mut MIB_IF_TABLE2 = ptr::null_mut();
    // SAFETY: Bei Erfolg zeigt table auf NumEntries Zeilen und wird genau einmal freigegeben.
    unsafe {
        let status = GetIfTable2(&mut table);
        if status != ERROR_SUCCESS {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        let rows = slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        let result = rows
            .iter()
            .filter_map(|row| {
                let flags = row.InterfaceAndOperStatusFlags._bitfield;
                // Filtertreiber spiegeln die Zähler ihres Adapters.
                if flags & FILTER_INTERFACE != 0 {
                    return None;
                }
                Some(Interface {
                    id: guid(&row.InterfaceGuid),
                    name: wide(&row.Alias),
                    physical: flags & HARDWARE_INTERFACE != 0,
                    loopback: row.Type == IF_TYPE_SOFTWARE_LOOPBACK,
                    up: row.OperStatus == IfOperStatusUp,
                    rx_bytes: row.InOctets,
                    tx_bytes: row.OutOctets,
                })
            })
            .collect();
        FreeMibTable(table.cast());
        Ok(result)
    }
}

/// IPv4-Adressen je Schnittstelle.
pub fn addresses() -> HashMap<String, Vec<String>> {
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size = 16 * 1024u32;
    let mut result: HashMap<String, Vec<String>> = HashMap::new();
    for _ in 0..4 {
        // u64 sorgt für die Ausrichtung, die IP_ADAPTER_ADDRESSES_LH braucht.
        let mut buffer = vec![0u64; size.div_ceil(8) as usize];
        let first: *mut IP_ADAPTER_ADDRESSES_LH = buffer.as_mut_ptr().cast();
        // SAFETY: buffer fasst size Bytes; die Listenzeiger zeigen in buffer hinein.
        unsafe {
            match GetAdaptersAddresses(AF_INET as u32, flags, ptr::null(), first, &mut size) {
                ERROR_BUFFER_OVERFLOW => continue,
                ERROR_SUCCESS => {}
                _ => return result,
            }
            let mut adapter = first;
            while !adapter.is_null() {
                let mut id: GUID = std::mem::zeroed();
                ConvertInterfaceLuidToGuid(&(*adapter).Luid, &mut id);
                let mut unicast = (*adapter).FirstUnicastAddress;
                while !unicast.is_null() {
                    let address: *const SOCKADDR_IN = (*unicast).Address.lpSockaddr.cast();
                    if !address.is_null() && (*address).sin_family == AF_INET {
                        let ip = u32::from_be((*address).sin_addr.S_un.S_addr);
                        result
                            .entry(guid(&id))
                            .or_default()
                            .push(Ipv4Addr::from(ip).to_string());
                    }
                    unicast = (*unicast).Next;
                }
                adapter = (*adapter).Next;
            }
        }
        return result;
    }
    result
}

/// Unter Windows liefert `interfaces` den Anzeigenamen bereits mit.
pub fn friendly_names() -> HashMap<String, String> {
    Default::default()
}
