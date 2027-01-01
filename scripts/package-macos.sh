#!/bin/bash
# Build a release for the Mac in dist/:
#
#   scripts/package-macos.sh
#
#   dist/Drift.app                 the app, for Apple silicon and Intel Macs alike
#   dist/Drift-<version>-Mac.dmg   the same in a disk image, to drag to Applications
#
# Needs Xcode's command line tools (xcode-select --install) and Rust's two Mac targets:
# rustup target add aarch64-apple-darwin x86_64-apple-darwin. Without the Intel one the app is
# built for Apple silicon only.
#
# The app is signed with a Developer ID certificate if the keychain has one, otherwise with the
# maker's own certificate if that's on this Mac, and ad hoc if neither is. With a certificate, macOS
# knows a new version for the same app, and keeps what the last one was allowed. It isn't notarised: on another Mac, the first open
# is with a right click and Open, or after allowing it in System Settings, Privacy & Security.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
[ -n "$version" ] || { echo "no version in Cargo.toml" >&2; exit 1; }
dist="$root/dist"
app="$dist/Drift.app"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Both kinds of Mac when Rust can build for both, in one binary.
targets=(aarch64-apple-darwin)
if rustup target list --installed 2>/dev/null | grep -qx x86_64-apple-darwin; then
    targets+=(x86_64-apple-darwin)
fi
args=()
for target in "${targets[@]}"; do args+=(--target "$target"); done
# The compiler writes where each source file was into the program. Not whose home folder that was.
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/build"
cargo build --release -p drift-macos "${args[@]}"
for target in "${targets[@]}"; do
    if grep -aqF "$HOME/" "target/$target/release/drift"; then echo "the program still names $HOME" >&2; exit 1; fi
done

rm -rf "$dist"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
binaries=()
for target in "${targets[@]}"; do binaries+=("target/$target/release/drift"); done
lipo -create "${binaries[@]}" -output "$app/Contents/MacOS/drift"

# The icon, from the same drawing as assets/icon.png but at full size, so it stays sharp at the
# largest size a Mac shows.
icons="$work/Drift.iconset"
mkdir -p "$icons"
source="$work/icon.png"
if ! sips -s format png -z 1024 1024 assets/icon.svg --out "$source" >/dev/null 2>&1; then
    sips -s format png -z 1024 1024 assets/icon.png --out "$source" >/dev/null
fi
for size in 16 32 128 256 512; do
    sips -z $size $size "$source" --out "$icons/icon_${size}x${size}.png" >/dev/null
    sips -z $((size * 2)) $((size * 2)) "$source" --out "$icons/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$app/Contents/Resources/Drift.icns"

# What macOS reads about the app: that it's a browser (it opens http and https links, and web
# pages), and why it would ask for the camera, the microphone and where the Mac is.
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Drift</string>
    <key>CFBundleDisplayName</key><string>Drift</string>
    <key>CFBundleExecutable</key><string>drift</string>
    <key>CFBundleIdentifier</key><string>io.github.beroris.drift</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>CFBundleIconFile</key><string>Drift</string>
    <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
    <key>CFBundleDevelopmentRegion</key><string>en</string>
    <key>LSMinimumSystemVersion</key><string>14.2</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.productivity</string>
    <key>NSPrincipalClass</key><string>NSApplication</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSAppTransportSecurity</key>
    <dict>
        <!-- Edge Add-ons hands out its packages from plain http. Drift checks each package's
             signature against the extension's id before using it, as Edge does. -->
        <key>NSExceptionDomains</key>
        <dict>
            <key>delivery.mp.microsoft.com</key>
            <dict>
                <key>NSIncludesSubdomains</key><true/>
                <key>NSExceptionAllowsInsecureHTTPLoads</key><true/>
            </dict>
        </dict>
    </dict>
    <key>NSHumanReadableCopyright</key><string>Drift is free software under the GNU GPL, version 3.</string>
    <key>NSCameraUsageDescription</key><string>A website you allow can use the camera.</string>
    <key>NSMicrophoneUsageDescription</key><string>A website you allow can use the microphone.</string>
    <key>NSLocationUsageDescription</key><string>A website you allow can learn where you are.</string>
    <key>NSLocationWhenInUseUsageDescription</key><string>A website you allow can learn where you are.</string>
    <key>CFBundleURLTypes</key>
    <array>
        <dict>
            <key>CFBundleURLName</key><string>Web address</string>
            <key>CFBundleTypeRole</key><string>Viewer</string>
            <key>CFBundleURLSchemes</key>
            <array><string>http</string><string>https</string></array>
        </dict>
    </array>
    <key>CFBundleDocumentTypes</key>
    <array>
        <dict>
            <key>CFBundleTypeName</key><string>Web page</string>
            <key>CFBundleTypeRole</key><string>Viewer</string>
            <key>LSHandlerRank</key><string>Alternate</string>
            <key>LSItemContentTypes</key>
            <array><string>public.html</string><string>public.xhtml</string><string>public.svg-image</string></array>
        </dict>
        <dict>
            <key>CFBundleTypeName</key><string>PDF document</string>
            <key>CFBundleTypeRole</key><string>Viewer</string>
            <key>LSHandlerRank</key><string>Alternate</string>
            <key>LSItemContentTypes</key>
            <array><string>com.adobe.pdf</string></array>
        </dict>
    </array>
</dict>
</plist>
PLIST
plutil -lint "$app/Contents/Info.plist" >/dev/null
printf 'APPL????' > "$app/Contents/PkgInfo"

# Signed with a Developer ID when there is one, otherwise with our own certificate, otherwise ad hoc.
identity=$(security find-identity -v -p codesigning 2>/dev/null | sed -n 's/.*"\(Developer ID Application: [^"]*\)".*/\1/p' | head -n 1)
if [ -n "$identity" ]; then
    codesign --force --options runtime --timestamp --sign "$identity" "$app"
    echo "signed with $identity"
elif [ -x "$HOME/.beroris-signing/sign-app.sh" ]; then
    "$HOME/.beroris-signing/sign-app.sh" "$app" io.github.beroris.drift
else
    codesign --force --sign - "$app"
    echo "signed ad hoc (no Developer ID certificate in the keychain)"
fi
codesign --verify --strict "$app"

# The disk image: the app, and a way to Applications to drag it to.
stage="$work/dmg"
mkdir -p "$stage"
cp -R "$app" "$stage/"
ln -s /Applications "$stage/Applications"
hdiutil create -quiet -volname "Drift $version" -srcfolder "$stage" -ov -format UDZO "$dist/Drift-$version-Mac.dmg"

echo "wrote $app ($(lipo -archs "$app/Contents/MacOS/drift"))"
echo "wrote $dist/Drift-$version-Mac.dmg"
