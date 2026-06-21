#!/bin/bash

# Install Flacsmith for current user only (no sudo required)
set -e

echo "🚀 Installing Flacsmith for current user..."

# Check for ffmpeg
if ! command -v ffmpeg &> /dev/null; then
    echo "⚠️  FFmpeg is required but not installed."
    echo "Please install it first:"
    echo "  sudo pacman -S ffmpeg    # Arch Linux"
    echo "  sudo apt install ffmpeg  # Ubuntu/Debian"
    echo "  sudo dnf install ffmpeg  # Fedora"
    exit 1
fi

echo "✅ FFmpeg found - continuing installation"

# Build the Rust application
echo "🔨 Building Rust application..."
cargo build --release

# Create user directories
echo "📁 Creating user application directories..."
mkdir -p ~/.local/bin
mkdir -p ~/.local/share/applications
mkdir -p ~/.local/share/icons/hicolor/scalable/apps
mkdir -p ~/.local/share/metainfo

# Install binary
echo "📦 Installing binary..."
cp target/release/flacsmith ~/.local/bin/

# Install desktop file
echo "📋 Installing desktop entry..."
cp org.flacsmith.Flacsmith.desktop ~/.local/share/applications/

# Install icon
echo "🎨 Installing application icon..."
cp Flacsmith.svg ~/.local/share/icons/hicolor/scalable/apps/org.flacsmith.Flacsmith.svg

# Install metainfo
echo "📄 Installing metadata..."
cp org.flacsmith.Flacsmith.metainfo.xml ~/.local/share/metainfo/

# Update desktop database
echo "🔄 Updating desktop database..."
update-desktop-database ~/.local/share/applications/ 2>/dev/null || true
gtk-update-icon-cache ~/.local/share/icons/hicolor/ 2>/dev/null || true

# Register "Open With" associations for folders + audio files
echo "🔗 Registering Open With associations..."
if [ -f "$(dirname "$0")/register-associations.sh" ]; then
    bash "$(dirname "$0")/register-associations.sh" || true
fi

# Set permissions
echo "🔐 Setting permissions..."
chmod +x ~/.local/bin/flacsmith

# Add ~/.local/bin to PATH if not already there
if [[ ":$PATH:" != *":$HOME/.local/bin:"* ]]; then
    echo ""
    echo "⚠️  Note: ~/.local/bin is not in your PATH"
    echo "Add this to your ~/.bashrc or ~/.zshrc:"
    echo '  export PATH="$HOME/.local/bin:$PATH"'
    echo ""
fi

echo ""
echo "✅ Installation complete!"
echo ""
echo "🎯 Flacsmith is now installed for current user:"
echo "   • Command line: flacsmith (if ~/.local/bin is in PATH)"
echo "   • Applications menu: Search for 'Flacsmith'"
echo "   • Location: ~/.local/bin/flacsmith"
echo ""
echo "🚀 You can now use the application!"
