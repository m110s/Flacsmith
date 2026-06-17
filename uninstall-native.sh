#!/bin/bash

# Uninstall Flacsmith from system
set -e

echo "🗑️ Uninstalling Flacsmith..."

# Remove files
sudo rm -f /usr/local/bin/flacsmith
sudo rm -f /usr/local/share/applications/org.flacsmith.Flacsmith.desktop
sudo rm -f /usr/local/share/icons/hicolor/scalable/apps/org.flacsmith.Flacsmith.svg
sudo rm -f /usr/local/share/metainfo/org.flacsmith.Flacsmith.metainfo.xml

# Update databases
sudo update-desktop-database /usr/local/share/applications/
sudo gtk-update-icon-cache /usr/local/share/icons/hicolor/ || true

echo "✅ Flacsmith uninstalled successfully!"
