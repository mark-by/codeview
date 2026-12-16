#!/bin/bash
set +x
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

fail() { printf '%s\n' "$*" >&2; exit 1; }
key_path=${CODEVIEW_SIGNING_KEY:-}
unset CODEVIEW_SIGNING_KEY UPDATE_UPLOAD_TOKEN
origin=https://updates.mark-by.ru
if [[ ${1:-} == --publish || ${1:-} == --local ]]; then
    keys="$HOME/.config/codeview"
    key_path="$keys/codeview.key"
    export CODEVIEW_UPDATE_ENDPOINT="$origin/api/desktop/updates/codeview/stable/{{target}}/{{arch}}/{{current_version}}"
    CODEVIEW_UPDATE_PUBLIC_KEY=$(base64 -i "$keys/codeview.pub")
    export CODEVIEW_UPDATE_PUBLIC_KEY
    if [[ $1 == --publish && ! -s "$keys/upload-token" ]]; then
        fail "Нет токена в $keys/upload-token."
    fi
fi
endpoint=${CODEVIEW_UPDATE_ENDPOINT:-}
public_key=${CODEVIEW_UPDATE_PUBLIC_KEY:-}
if [[ -n "$endpoint$public_key$key_path" ]]; then
    [[ $endpoint == https://?*/'{{target}}/{{arch}}/{{current_version}}' &&
       $endpoint != *['?#@']* ]] || fail 'Нужен полный шаблон HTTPS в CODEVIEW_UPDATE_ENDPOINT.'
    [[ -n "$public_key" && -f "$key_path" && -r "$key_path" ]] ||
        fail 'Нужны CODEVIEW_UPDATE_PUBLIC_KEY и читаемый файл CODEVIEW_SIGNING_KEY.'
    command -v minisign >/dev/null || fail 'Нужен minisign для проверки подписи обновления.'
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

check_release() {
    local status remote branch head tags releases
    status=$(git status --porcelain --untracked-files=all)
    [[ -z "$status" ]] || fail 'Для публикации нужно чистое рабочее дерево.'
    [[ $(git rev-parse HEAD) == "$commit" ]] || fail 'HEAD изменился во время сборки.'
    branch=$(git symbolic-ref --quiet --short HEAD) || fail 'Переключитесь на ветку из origin.'
    remote=$(git remote get-url origin)
    [[ ${remote%.git} =~ ^(https://github\.com/|git@github\.com:|ssh://git@github\.com/)([A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+)$ ]] ||
        fail 'origin должен указывать на репозиторий github.com.'
    [[ -z "$github_repo" || "$github_repo" == "${BASH_REMATCH[2]}" ]] || fail 'Адрес origin изменился.'
    github_repo=${BASH_REMATCH[2]}
    head=$(git ls-remote --exit-code origin "refs/heads/$branch")
    [[ ${head%%$'\t'*} == "$commit" ]] || fail "Отправьте ветку $branch в origin."
    tags=$(git ls-remote origin "refs/tags/$tag")
    [[ -z "$tags" ]] || fail "Тег $tag уже существует на origin."
    releases=$(gh api --hostname github.com --paginate "repos/$github_repo/releases?per_page=100" \
        --jq ".[] | select(.tag_name == \"$tag\") | .id") || fail 'Проверьте авторизацию gh.'
    [[ -z "$releases" ]] || fail "Релиз или черновик $tag уже существует на GitHub."
}

if [[ ${1:-} == --publish ]]; then
    command -v gh >/dev/null || fail 'Для публикации нужен GitHub CLI (gh).'
    unset GH_DEBUG
    export GH_PROMPT_DISABLED=1
    github_repo=
    commit=$(git rev-parse --verify HEAD)
    package=$(cargo pkgid --locked -p codeview-app)
    tag="v${package##*@}"
    check_release
fi

target=${CARGO_TARGET_DIR:-target}
# Разделитель Cargo сохраняет пробелы в путях. Более точные замены идут последними.
flags=${RUSTFLAGS:-}
flags=${CARGO_ENCODED_RUSTFLAGS-${flags// /$'\x1f'}}
for mapping in "$HOME=/home" "${CARGO_HOME:-$HOME/.cargo}=/cargo" \
    "${RUSTUP_HOME:-$HOME/.rustup}=/rustup" "$PWD=/codeview"; do
    flags+="${flags:+$'\x1f'}--remap-path-prefix=$mapping"
done
# После смены workspace.package.version Cargo обновляет версии пакетов в Cargo.lock.
RUSTC_WORKSPACE_WRAPPER="$PWD/packaging/macos/release-rustc.sh" \
    CARGO_ENCODED_RUSTFLAGS="$flags" cargo build --release --package codeview-app --bin codeview --target-dir "$target"
package=$(cargo pkgid --locked -p codeview-app)
version=${package##*@}
release="$target/release"
bundle="$release/bundle"
work=$(mktemp -d "$release/.codeview.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
app="$work/image/CodeView.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
install -m 755 "$release/codeview" "$app/Contents/MacOS/CodeView"
if LC_ALL=C /usr/bin/grep -aEq -e 'crates/[a-zA-Z0-9_-]+/src/[^[:space:]]*\.rs' -e '/Users/' "$app/Contents/MacOS/CodeView"; then
    fail 'В бинарном файле остались пути к исходникам. Выпуск остановлен.'
elif [[ $? != 1 ]]; then
    fail 'Не удалось проверить пути к исходникам.'
fi
if LC_ALL=C /usr/bin/grep -aFq -e "$HOME/" -e "$PWD/" "$app/Contents/MacOS/CodeView"; then
    fail 'В бинарном файле остались локальные пути. Выпуск остановлен.'
elif [[ $? != 1 ]]; then
    fail 'Не удалось проверить пути в бинарном файле.'
fi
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
[[ $arch == arm64 ]] || fail "Нужна сборка для Apple Silicon (arm64), получено: $arch."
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

archive="$work/CodeView.app.tar.gz"
if [[ -n "$key_path" ]]; then
    COPYFILE_DISABLE=1 tar -czf "$archive" -C "$work/image" CodeView.app
    comment="timestamp:$(date +%s)"$'\t'"version:$version"
    minisign -S -s "$key_path" -t "$comment" -m "$archive" -x "$work/signature"
    base64 -i "$work/signature" > "$archive.sig"
    printf '%s' "$public_key" | base64 -D > "$work/update.pub"
    base64 -D -i "$archive.sig" > "$work/update.sig"
    minisign -Vq -p "$work/update.pub" -m "$archive" -x "$work/update.sig" ||
        fail 'Подпись архива не соответствует CODEVIEW_UPDATE_PUBLIC_KEY.'
    awk -F '\t' -v version="version:$version" '
        NR == 3 && /^trusted comment: / && $NF == version { found=1 }
        END { exit !found }
    ' "$work/update.sig" || fail "Подпись не подтверждает версию $version."
fi

if [[ ${1:-} == --publish ]]; then
    [[ $tag == "v$version" ]] || fail 'Версия изменилась во время сборки.'
    check_release
    token=$(<"$keys/upload-token")
    [[ $token =~ ^[A-Za-z0-9_-]+$ ]] || fail 'Неверный формат токена.'
    notes=${NOTES:-CodeView $version}
    gh release create "$tag" "$dmg" --repo "github.com/$github_repo" \
        --draft --target "$commit" --title "$tag" --notes "$notes" ||
        fail "Не удалось создать черновик $tag с DMG. Проверьте GitHub."
    echo "При сбое проверьте черновик $tag и состояние обновления на сервере."
    status=$(printf 'Authorization: Bearer %s\n' "$token" |
        curl -q -sS -H @- -o /dev/null -w '%{http_code}' \
            -F "updater_artifact=@$archive" -F "signature=@$archive.sig" \
            -F "extra_artifacts=@$dmg" --form-string "notes=$notes" \
            "$origin/api/admin/desktop/releases/codeview/stable/$version/darwin-aarch64")
    case "$status" in
        201) echo "Обновление CodeView $version загружено." ;;
        409) fail "Версия $version уже опубликована. Измените workspace.package.version в Cargo.toml." ;;
        *) fail "Сервер публикации вернул HTTP $status." ;;
    esac
    gh release edit "$tag" --repo "github.com/$github_repo" --draft=false ||
        fail "Обновление загружено. Проверьте публикацию $tag на GitHub."
    echo "Релиз $tag опубликован."
fi

# Заменяем предыдущую сборку только после проверки нового образа.
mkdir -p "$bundle/macos" "$bundle/dmg"
if [[ -e "$bundle/macos/CodeView.app" ]]; then
    mv "$bundle/macos/CodeView.app" "$work/previous.app"
fi
mv "$app" "$bundle/macos/"
mv "$dmg" "$bundle/dmg/"
if [[ -n "$key_path" ]]; then
    mv "$archive" "$archive.sig" "$bundle/macos/"
    printf '%s\n' "$bundle/macos/CodeView.app.tar.gz" "$bundle/macos/CodeView.app.tar.gz.sig"
fi
if [[ "$identity" == - ]]; then
    echo "Приложение подписано ad hoc. Образ DMG без подписи. Apple не заверяла эту сборку."
fi
printf '%s\n' "$bundle/macos/CodeView.app" "$bundle/dmg/$name"
