#!/bin/bash
# Baut dist/NetPulse.app (Universal) und dist/NetPulse-<Version>.dmg.
# Optional: SIGN_IDENTITY="Developer ID Application: …" sowie NOTARY_KEY, NOTARY_KEY_ID
# und NOTARY_ISSUER (App-Store-Connect-API-Schlüssel) für die Notarisierung.
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
export MACOSX_DEPLOYMENT_TARGET=13.0
cargo build --release --locked --bin netpulse \
  --target aarch64-apple-darwin --target x86_64-apple-darwin

app=dist/NetPulse.app
dmg=dist/NetPulse-$version.dmg
rm -rf "$app" "$dmg"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create -output "$app/Contents/MacOS/netpulse" \
  target/aarch64-apple-darwin/release/netpulse target/x86_64-apple-darwin/release/netpulse
cp assets/icon.icns "$app/Contents/Resources/"
sed "s/@VERSION@/$version/g" assets/Info.plist > "$app/Contents/Info.plist"
plutil -lint -s "$app/Contents/Info.plist"

if [[ -n "${SIGN_IDENTITY:-}" ]]; then
  codesign --force --options runtime --timestamp --sign "$SIGN_IDENTITY" "$app"
else
  echo "Hinweis: nur ad hoc signiert, Gatekeeper warnt auf fremden Macs."
  codesign --force --sign - "$app"
fi
codesign --verify --strict "$app"

staging=$(mktemp -d)
trap 'rm -rf "$staging"' EXIT
cp -R "$app" "$staging/"
ln -s /Applications "$staging/Applications"
# hdiutil scheitert gelegentlich mit "Resource busy", wenn das System das Abbild noch prüft.
for attempt in 1 2 3; do
  hdiutil create -volname NetPulse -srcfolder "$staging" -format UDZO -ov "$dmg" && break
  [[ $attempt == 3 ]] && exit 1
  sleep 3
done

if [[ -n "${SIGN_IDENTITY:-}" ]]; then
  codesign --timestamp --sign "$SIGN_IDENTITY" "$dmg"
  if [[ -n "${NOTARY_KEY:-}" ]]; then
    xcrun notarytool submit "$dmg" --key "$NOTARY_KEY" --key-id "$NOTARY_KEY_ID" \
      --issuer "$NOTARY_ISSUER" --wait
    xcrun stapler staple "$dmg"
  fi
fi
echo "Fertig: $dmg"
