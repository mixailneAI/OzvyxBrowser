#!/usr/bin/env bash
set -euo pipefail

script_dir="$(CDPATH= cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(CDPATH= cd -- "$script_dir/.." && pwd)"
cd "$repo_root"

version="$(awk -F'"' '
  /^\[package\][[:space:]]*$/ { in_package=1; next }
  /^\[/ { in_package=0 }
  in_package && /^version[[:space:]]*=/ { print $2; exit }
' Cargo.toml)"
if [[ -z "$version" ]]; then
  echo "Cannot read Cargo package version" >&2
  exit 1
fi

binary="target/release/OzvyxBrowser"
if [[ ! -f "$binary" ]]; then
  echo "Missing release binary: $binary" >&2
  exit 1
fi

required_assets=(
  assets/ozvyx-browser.png
  assets/ozvyx-browser.ico
)
if grep -q 'ozvyx-browser\.rgba' src/main.rs 2>/dev/null; then
  required_assets+=(assets/ozvyx-browser.rgba)
fi
for asset in "${required_assets[@]}"; do
  if [[ ! -f "$asset" ]]; then
    echo "Missing required asset: $asset" >&2
    exit 1
  fi
done

root="dist/linux-root"
app_dir="$root/opt/ozvyxbrowser"
artifact_dir="dist/linux-artifacts"
rm -rf "$root" "$artifact_dir"
mkdir -p "$app_dir" "$root/DEBIAN" "$root/usr/bin" \
  "$root/usr/share/applications" "$root/usr/share/pixmaps" "$artifact_dir"

install -m 0755 "$binary" "$app_dir/OzvyxBrowser"
cp ./*.html "$app_dir/"
# Copy the complete asset directory, including the compile-time RGBA icon.
cp -R assets "$app_dir/"
cp LICENSE "$app_dir/LICENSE"
cp assets/ozvyx-browser.png "$root/usr/share/pixmaps/ozvyx-browser.png"
ln -sfn /opt/ozvyxbrowser/OzvyxBrowser "$root/usr/bin/ozvyxbrowser"

cat > "$root/usr/share/applications/ozvyxbrowser.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=OzvyxBrowser
Comment=Fast, private browser with tabs, search and incognito mode.
Exec=/opt/ozvyxbrowser/OzvyxBrowser
Icon=ozvyx-browser
Terminal=false
Categories=Network;WebBrowser;
StartupWMClass=OzvyxBrowser
EOF

if command -v dpkg-shlibdeps >/dev/null 2>&1; then
  deps="$(dpkg-shlibdeps -O "$app_dir/OzvyxBrowser" 2>/dev/null | sed -n 's/^shlibs:Depends=//p' | head -n 1 || true)"
fi
if [[ -z "${deps:-}" ]]; then
  deps='libwebkit2gtk-4.1-0, libssl3t64 | libssl3, libc6'
fi
arch="$(dpkg --print-architecture 2>/dev/null || uname -m)"

cat > "$root/DEBIAN/control" <<EOF
Package: ozvyxbrowser
Version: $version
Section: utils
Priority: optional
Architecture: $arch
Maintainer: mixailneAI
Depends: $deps
Description: OzvyxBrowser
 Fast, private browser with tabs, search and incognito mode.
EOF

package="OzvyxBrowser-Setup-$version.deb"
rm -f "dist/$package" "$artifact_dir/$package"
dpkg-deb --build "$root" "dist/$package"
cp "dist/$package" "$artifact_dir/$package"
echo "Built $artifact_dir/$package"
