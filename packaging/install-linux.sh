#!/bin/sh
# Install a previously downloaded El Pórtico AppImage for this user only.
set -eu
[ "$(uname -sm)" = 'Linux x86_64' ] || { echo 'Se requiere Linux x86_64.' >&2; exit 1; }
[ "$#" = 1 ] && [ -f "$1" ] || { echo 'Uso: sh install-linux.sh archivo.AppImage' >&2; exit 2; }
root=${XDG_DATA_HOME:-$HOME/.local/share}
case "$root" in /*) ;; *) echo 'XDG_DATA_HOME debe ser absoluto.' >&2; exit 2;; esac
# A desktop Exec value is not a shell command; reject reserved characters.
case "$root" in *[!a-zA-Z0-9_./\ -]*) echo 'Ruta de instalación no compatible.' >&2; exit 2;; esac
app="$root/el-portico-release/El-Portico.AppImage"
install -d "$root/el-portico-release" "$root/applications"
tmp=$(mktemp "$root/el-portico-release/.install.XXXXXX"); trap 'rm -f "$tmp"' EXIT
install -m 755 -- "$1" "$tmp"; mv -f -- "$tmp" "$app"
printf '%s\n' '[Desktop Entry]' 'Type=Application' 'Name=El Pórtico' "Exec=\"$app\"" 'Terminal=false' 'Categories=Office;' > "$root/applications/el-portico-release.desktop"
echo 'Instalado. Buscá El Pórtico en el lanzador.'
