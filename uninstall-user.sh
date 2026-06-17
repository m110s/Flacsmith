#!/bin/bash

# Uninstall Flacsmith from current user (no sudo required)
set -e

echo "🗑️ Uninstalling Flacsmith from user installation..."

# Remove files
rm -f ~/.local/bin/flacsmith
rm -f ~/.local/share/applications/org.flacsmith.Flacsmith.desktop
rm -f ~/.local/share/icons/hicolor/scalable/apps/org.flacsmith.Flacsmith.svg
rm -f ~/.local/share/metainfo/org.flacsmith.Flacsmith.metainfo.xml

# Update databases
update-desktop-database ~/.local/share/applications/ 2>/dev/null || true
gtk-update-icon-cache ~/.local/share/icons/hicolor/ 2>/dev/null || true

echo "✅ Flacsmith uninstalled successfully from user installation!"
