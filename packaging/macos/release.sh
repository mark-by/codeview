#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/../.."

if [[ $(uname -s) != Darwin ]]; then
    echo "Для сборки DMG нужна macOS." >&2
    exit 1
fi

identity=${APPLE_SIGNING_IDENTITY--}
profile=${APPLE_NOTARY_PROFILE:-}
if [[ -z "$identity" || ( "$identity" == - && -n "$profile" ) ]]; then
    echo "Укажите APPLE_SIGNING_IDENTITY. Для нотариального заверения нужен Developer ID Application." >&2
    exit 1
fi

sign() {
    local path=$1
    shift
    if [[ "$identity" != - ]]; then
        set -- "$@" --timestamp
    fi
    codesign --force --sign "$identity" "$@" "$path"
    codesign --verify --strict --verbose "$path"
}

make_icon() {
    local icons="$work/CodeView.iconset" size
    mkdir "$icons"
    for size in 16 32 128 256 512; do
        sips -z "$size" "$size" packaging/macos/CodeView.png \
            --out "$icons/icon_${size}x${size}.png" >/dev/null
        sips -z "$((size * 2))" "$((size * 2))" packaging/macos/CodeView.png \
            --out "$icons/icon_${size}x${size}@2x.png" >/dev/null
    done
    iconutil -c icns "$icons" -o "$app/Contents/Resources/CodeView.icns"
}

target=${CARGO_TARGET_DIR:-target}
cargo build --locked --release --package codeview-app --bin codeview --target-dir "$target"
package=$(cargo pkgid --locked -p codeview-app)
version=${package##*@}
release="$target/release"
bundle="$release/bundle"
work=$(mktemp -d "$release/.codeview.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
app="$work/image/CodeView.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
install -m 755 "$release/codeview" "$app/Contents/MacOS/CodeView"
make_icon

plist="$app/Contents/Info.plist"
plutil -create xml1 "$plist"
plutil -insert CFBundleIdentifier -string dev.codeview.app "$plist"
plutil -insert CFBundleName -string CodeView "$plist"
plutil -insert CFBundleExecutable -string CodeView "$plist"
plutil -insert CFBundleIconFile -string CodeView.icns "$plist"
plutil -insert CFBundlePackageType -string APPL "$plist"
plutil -insert CFBundleInfoDictionaryVersion -string 6.0 "$plist"
plutil -insert CFBundleShortVersionString -string "${version%%[-+]*}" "$plist"
plutil -insert CFBundleVersion -string "${version%%[-+]*}" "$plist"
plutil -insert LSApplicationCategoryType -string public.app-category.developer-tools "$plist"
plutil -insert NSHighResolutionCapable -bool YES "$plist"
plutil -lint "$plist"
sign "$app" --options runtime

arch=$(lipo -archs "$app/Contents/MacOS/CodeView")
name="CodeView_${version}_${arch}.dmg"
dmg="$work/$name"
ln -s /Applications "$work/image/Applications"
hdiutil create -volname CodeView -srcfolder "$work/image" -fs HFS+ -format UDZO "$dmg"
if [[ "$identity" != - ]]; then
    sign "$dmg"
fi
if [[ -n "$profile" ]]; then
    xcrun notarytool submit "$dmg" --keychain-profile "$profile" --wait
    xcrun stapler staple "$dmg"
    xcrun stapler validate "$dmg"
fi
hdiutil verify "$dmg"

# Заменяем предыдущую сборку только после проверки нового образа.
mkdir -p "$bundle/macos" "$bundle/dmg"
if [[ -e "$bundle/macos/CodeView.app" ]]; then
    mv "$bundle/macos/CodeView.app" "$work/previous.app"
fi
mv "$app" "$bundle/macos/"
mv "$dmg" "$bundle/dmg/"
if [[ "$identity" == - ]]; then
    echo "Приложение подписано ad hoc. Образ DMG без подписи. Apple не заверяла эту сборку."
fi
printf '%s\n' "$bundle/macos/CodeView.app" "$bundle/dmg/$name"
