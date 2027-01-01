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

bundle="dist/macos/OzvyxBrowser.app"
contents="$bundle/Contents"
resources="$contents/Resources"
artifact_dir="dist/macos-artifacts"
rm -rf dist/macos "$artifact_dir"
mkdir -p "$contents/MacOS" "$resources" "$artifact_dir"

install -m 0755 "$binary" "$contents/MacOS/OzvyxBrowser"
cp ./*.html "$resources/"
# Copy the complete asset directory, including the compile-time RGBA icon.
cp -R assets "$resources/"
cp LICENSE "$resources/LICENSE"

cat > "$contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key>
  <string>OzvyxBrowser</string>
  <key>CFBundleDisplayName</key>
  <string>OzvyxBrowser</string>
  <key>CFBundleIdentifier</key>
  <string>com.mixailneai.ozvyxbrowser</string>
  <key>CFBundleExecutable</key>
  <string>OzvyxBrowser</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>$version</string>
  <key>CFBundleVersion</key>
  <string>$version</string>
  <key>LSMinimumSystemVersion</key>
  <string>11.0</string>
  <key>LSApplicationCategoryType</key>
  <string>public.app-category.productivity</string>
  <key>NSHighResolutionCapable</key>
  <true/>
</dict>
</plist>
EOF

package="OzvyxBrowser-Setup-$version.pkg"
rm -f "dist/$package" "$artifact_dir/$package"
pkgbuild --root dist/macos \
  --identifier com.mixailneai.ozvyxbrowser \
  --version "$version" \
  --install-location /Applications \
  "dist/$package"
cp "dist/$package" "$artifact_dir/$package"
echo "Built $artifact_dir/$package"
