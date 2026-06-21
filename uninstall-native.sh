#!/bin/bash

# Uninstall Flacsmith from system
set -e

APP_ID="org.flacsmith.Flacsmith"

echo "🗑️ Uninstalling Flacsmith..."

# Binar (nova i eventualno stara lokacija)
sudo rm -f /usr/local/bin/flacsmith
sudo rm -f /usr/bin/flacsmith

# Desktop / ikone / metainfo — čistimo OBE sistemske lokacije
# (/usr/share je trenutna, /usr/local/share su starije verzije).
for base in /usr/share /usr/local/share; do
    sudo rm -f "$base/applications/$APP_ID.desktop"
    sudo rm -f "$base/icons/hicolor/scalable/apps/$APP_ID.svg"
    for sz in 48x48 64x64 128x128 256x256; do
        sudo rm -f "$base/icons/hicolor/$sz/apps/$APP_ID.png"
    done
    sudo rm -f "$base/metainfo/$APP_ID.metainfo.xml"
done

# Osveži baze za obe lokacije
sudo update-desktop-database /usr/share/applications/ 2>/dev/null || true
sudo update-desktop-database /usr/local/share/applications/ 2>/dev/null || true
sudo gtk-update-icon-cache /usr/share/icons/hicolor/ 2>/dev/null || true
sudo gtk-update-icon-cache /usr/local/share/icons/hicolor/ 2>/dev/null || true

echo "✅ Flacsmith uninstalled successfully!"
echo "ℹ️  Napomena: Open With asocijacije u ~/.config/mimeapps.list nisu dirane."
