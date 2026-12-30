use super::Interface;
use objc2_core_foundation::CFRetained;
use objc2_system_configuration::SCNetworkInterface;
use std::collections::HashMap;
use std::ffi::CStr;
use std::net::Ipv4Addr;
use std::{io, mem, ptr};

/// Physische Adapter heißen unter macOS enX. Bridges, VPN (utun), AWDL und Loopback
/// tragen andere Namen und würden Traffic doppelt zählen.
fn is_physical(name: &str) -> bool {
    name.strip_prefix("en")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

pub fn interfaces() -> io::Result<Vec<Interface>> {
    let buffer = interface_messages()?;
    let mut result = Vec::new();
    let mut offset = 0;
    // Jede Nachricht beginnt mit Länge (u16), Version (u8) und Typ (u8).
    while offset + 4 <= buffer.len() {
        let length = u16::from_ne_bytes([buffer[offset], buffer[offset + 1]]) as usize;
        if length < 4 || offset + length > buffer.len() {
            break;
        }
        let is_info = i32::from(buffer[offset + 3]) == libc::RTM_IFINFO2;
        if is_info && length >= mem::size_of::<libc::if_msghdr2>() {
            // SAFETY: Größe geprüft; read_unaligned verlangt keine Ausrichtung.
            let message: libc::if_msghdr2 =
                unsafe { ptr::read_unaligned(buffer.as_ptr().add(offset).cast()) };
            let header = mem::size_of::<libc::if_msghdr2>();
            if let Some(id) = link_name(&buffer[offset + header..offset + length]) {
                let data = message.ifm_data;
                result.push(Interface {
                    physical: is_physical(&id),
                    loopback: message.ifm_flags & libc::IFF_LOOPBACK != 0,
                    up: message.ifm_flags & libc::IFF_RUNNING != 0,
                    rx_bytes: data.ifi_ibytes,
                    tx_bytes: data.ifi_obytes,
                    name: id.clone(),
                    id,
                });
            }
        }
        offset += length;
    }
    Ok(result)
}

fn interface_messages() -> io::Result<Vec<u8>> {
    let mut mib = [libc::CTL_NET, libc::PF_ROUTE, 0, 0, libc::NET_RT_IFLIST2, 0];
    // Zwischen beiden Aufrufen kann eine Schnittstelle dazukommen, daher einige Versuche.
    for _ in 0..4 {
        let mut length = 0;
        // SAFETY: mib und length sind gültig, ohne Puffer wird nur die Größe geliefert.
        let status = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                6,
                ptr::null_mut(),
                &mut length,
                ptr::null_mut(),
                0,
            )
        };
        if status != 0 {
            return Err(io::Error::last_os_error());
        }
        length += 1024;
        let mut buffer = vec![0u8; length];
        // SAFETY: buffer ist length Bytes groß.
        let status = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                6,
                buffer.as_mut_ptr().cast(),
                &mut length,
                ptr::null_mut(),
                0,
            )
        };
        if status == 0 {
            buffer.truncate(length);
            return Ok(buffer);
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(libc::ENOMEM) {
            return Err(error);
        }
    }
    Err(io::Error::from_raw_os_error(libc::ENOMEM))
}

/// Name aus der angehängten sockaddr_dl. if_indextoname wäre einfacher, liest aber bei
/// jedem Aufruf die gesamte Schnittstellenliste neu.
fn link_name(address: &[u8]) -> Option<String> {
    // Aufbau: Länge, Familie, Index (2), Typ, Namenslänge, Adresslänge, Selektorlänge, Daten.
    if i32::from(*address.get(1)?) != libc::AF_LINK {
        return None;
    }
    let length = usize::from(*address.get(5)?);
    let name = address.get(8..8 + length)?;
    (!name.is_empty()).then(|| String::from_utf8_lossy(name).into_owned())
}

/// IPv4-Adressen je Schnittstelle.
pub fn addresses() -> HashMap<String, Vec<String>> {
    let mut result: HashMap<String, Vec<String>> = HashMap::new();
    let mut list = ptr::null_mut();
    // SAFETY: Die Liste wird nur bis freeifaddrs gelesen, Zeiger werden vorher geprüft.
    unsafe {
        if libc::getifaddrs(&mut list) != 0 {
            return result;
        }
        let mut entry = list;
        while !entry.is_null() {
            let address = (*entry).ifa_addr;
            if !address.is_null() && i32::from((*address).sa_family) == libc::AF_INET {
                let ip = ptr::read_unaligned(address.cast::<libc::sockaddr_in>())
                    .sin_addr
                    .s_addr;
                let name = CStr::from_ptr((*entry).ifa_name)
                    .to_string_lossy()
                    .into_owned();
                result
                    .entry(name)
                    .or_default()
                    .push(Ipv4Addr::from(u32::from_be(ip)).to_string());
            }
            entry = (*entry).ifa_next;
        }
        libc::freeifaddrs(list);
    }
    result
}

/// Namen wie "Ethernet" oder "WLAN" aus den Systemeinstellungen.
pub fn friendly_names() -> HashMap<String, String> {
    let list = SCNetworkInterface::all();
    // SAFETY: Laut Dokumentation enthält das Array nur SCNetworkInterface-Objekte.
    let list = unsafe {
        CFRetained::cast_unchecked::<objc2_core_foundation::CFArray<SCNetworkInterface>>(list)
    };
    list.iter()
        .filter_map(|i| {
            Some((
                i.bsd_name()?.to_string(),
                i.localized_display_name()?.to_string(),
            ))
        })
        .collect()
}
