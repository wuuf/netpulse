# NetPulse

Zeigt Download und Upload in der macOS-Menüleiste (ab macOS 13) und neben dem
Infobereich der Windows-Taskleiste (Windows 10/11). Alles läuft lokal: keine Telemetrie,
keine eigenen Netzwerkverbindungen, keine Administratorrechte.

**Stand:** macOS ist auf Apple Silicon ausprobiert. Der Windows-Teil ist bisher nur
kompiliergeprüft und lief noch auf keinem Windows-Rechner.

## Bauen

    cargo run --bin netpulse-cli     # Messung im Terminal
    cargo test
    scripts/bundle-macos.sh          # dist/NetPulse.app und .dmg (Universal)
    scripts/package-windows.ps1      # .exe und .msi, auf Windows mit WiX 3.14

Liegt Rust im Projektordner, vorher `source .toolchain/env` ausführen.

## Einstellungen

Über das Menü. Gespeichert wird in `~/Library/Application Support/NetPulse/config.json`
bzw. `%APPDATA%\NetPulse\config.json`. Unter Windows Autostart vor der Deinstallation
ausschalten, der Eintrag bleibt sonst wirkungslos zurück.

"Automatisch" summiert alle physischen Adapter. VPN, Bridges und Loopback zählen nicht mit,
weil ihr Traffic sonst doppelt erschiene.

## Signieren

Ohne Zertifikat warnen Gatekeeper und SmartScreen. Für macOS nutzt der Workflow bei
Versions-Tags (`v1.0.0`) diese Repository-Secrets: `MACOS_CERTIFICATE_P12` (Base64),
`MACOS_CERTIFICATE_PASSWORD`, `MACOS_SIGN_IDENTITY`, `MACOS_NOTARY_KEY_P8`,
`MACOS_NOTARY_KEY_ID`, `MACOS_NOTARY_ISSUER`. Die Windows-Signatur ist noch nicht
eingebaut, sie hängt vom gewählten Zertifikatsanbieter ab.

Lizenz: MIT
