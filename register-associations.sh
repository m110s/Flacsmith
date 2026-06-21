#!/bin/bash
# Registruje Flacsmith kao opciju u "Open With" za foldere i audio fajlove.
#
# Pozadina: update-desktop-database popunjava mimeinfo.cache iz MimeType= polja
# desktop fajla, ali GNOME Files (GLib) ne pokazuje pouzdano cache-bazirane
# asocijacije za inode/directory. Pouzdan način (isti koji koriste easytag/kid3)
# je upis u [Added Associations] korisničkog ~/.config/mimeapps.list.
#
# Idempotentno: bezbedno se može pokrenuti više puta. Ne dira [Default Applications]
# (Flacsmith NE postaje podrazumevani fajl menadžer/plejer).

set -e

DESKTOP="org.flacsmith.Flacsmith.desktop"
MIMES="inode/directory audio/flac audio/x-flac audio/mpeg audio/mp4 audio/x-m4a audio/aac audio/ogg audio/x-vorbis+ogg audio/opus audio/x-opus+ogg audio/x-wav audio/x-aiff audio/x-ape audio/x-wavpack"

# Odredi pravi korisnički HOME (i kad se skripta zove preko sudo).
if [ -n "$SUDO_USER" ]; then
    USER_HOME=$(getent passwd "$SUDO_USER" | cut -d: -f6)
else
    USER_HOME="$HOME"
fi
MIMEAPPS="$USER_HOME/.config/mimeapps.list"

mkdir -p "$(dirname "$MIMEAPPS")"
[ -f "$MIMEAPPS" ] || printf '[Default Applications]\n\n[Added Associations]\n' > "$MIMEAPPS"

python3 - "$MIMEAPPS" "$DESKTOP" $MIMES <<'PY'
import sys, pathlib
path = pathlib.Path(sys.argv[1])
desk = sys.argv[2]
mimes = sys.argv[3:]

lines = path.read_text().splitlines()

# Pronađi granice [Added Associations] sekcije.
start = None
for i, l in enumerate(lines):
    if l.strip() == "[Added Associations]":
        start = i
        break
if start is None:
    if lines and lines[-1].strip() != "":
        lines.append("")
    lines.append("[Added Associations]")
    start = len(lines) - 1

end = len(lines)
for i in range(start + 1, len(lines)):
    if lines[i].startswith("["):
        end = i
        break

# Mapiraj postojeće ključeve unutar sekcije.
keys = {}
for i in range(start + 1, end):
    if "=" in lines[i] and not lines[i].startswith("["):
        keys[lines[i].split("=", 1)[0]] = i

for m in mimes:
    if m in keys:
        idx = keys[m]
        if desk not in lines[idx]:
            v = lines[idx].rstrip()
            if not v.endswith(";"):
                v += ";"
            lines[idx] = v + desk + ";"
    else:
        new = f"{m}={desk};"
        lines.insert(end, new)
        end += 1

path.write_text("\n".join(lines) + "\n")
print(f"Registered {desk} for {len(mimes)} types in {path}")
PY

# Osveži desktop bazu (mimeinfo.cache) za korisničke i sistemske direktorijume.
update-desktop-database "$USER_HOME/.local/share/applications" 2>/dev/null || true
update-desktop-database /usr/share/applications 2>/dev/null || true

echo "✅ Flacsmith registered in Open With (folders + audio files)."
echo "   Restart Nautilus to see it now:  nautilus -q"
