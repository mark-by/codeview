#!/bin/bash
set -euo pipefail

# Фикстура не наследует ключи, настройки Apple и токены разработчика.
if [[ ${1:-} != --fixture ]]; then
    exec env -i PATH=/usr/bin:/bin TZ=UTC /bin/bash "$0" --fixture
fi
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/project/packaging/macos" "$work/bin"
cp "$(dirname "$0")/../release.sh" "$work/project/packaging/macos/"
export PATH="$work/bin:$PATH" CARGO_TARGET_DIR="$work/build"
export CODEVIEW_UPDATE_ENDPOINT='https://updates.invalid/codeview/stable/{{target}}/{{arch}}/{{current_version}}'
export CODEVIEW_UPDATE_PUBLIC_KEY=$(printf 'fixture public key' | base64)
export HOME="$work/home"
export EVENTS="$work/events"
keys="$HOME/.config/codeview"
mkdir -p "$keys"
printf 'fixture public key' > "$keys/codeview.pub"
printf 'Не ключ\n' > "$keys/codeview.key"
printf 'fixture-token\n' > "$keys/upload-token"
export CODEVIEW_SIGNING_KEY="$keys/codeview.key"

cat > "$work/bin/fixture" <<'SH'
#!/bin/bash
set -eu
case "${0##*/}" in
    git)
        case "$1" in
            status) ;;
            rev-parse) echo abc123 ;;
            symbolic-ref) echo main ;;
            remote) echo git@github.com:fixture/codeview.git ;;
            ls-remote)
                case "${@: -1}" in
                    refs/heads/main) printf 'abc123\trefs/heads/main\n' ;;
                    refs/tags/v1.2.3) echo "${FIXTURE_TAG:-}" ;;
                    *) exit 1 ;;
                esac ;;
            *) exit 1 ;;
        esac ;;
    gh)
        if [[ $1 == api ]]; then echo "${FIXTURE_DRAFT:-}"; exit; fi
        [[ $1 == release && $3 == v1.2.3 && "$*" == *"--repo github.com/fixture/codeview"* ]]
        case "$2" in
            create) [[ -f $4 && $4 == */CodeView_1.2.3_arm64.dmg &&
                       "$*" == *"--draft --target abc123"* ]] ;;
            edit) [[ "$*" == *"--draft=false"* ]] ;;
            *) exit 1 ;;
        esac
        echo "$2" >> "$EVENTS" ;;
    cargo)
        [[ -z ${CODEVIEW_SIGNING_KEY+x} && -z ${UPDATE_UPLOAD_TOKEN+x} ]] || exit 78
        if [[ $1 == pkgid ]]; then echo 'codeview-app@1.2.3'; else
            mkdir -p "$CARGO_TARGET_DIR/release"
            printf 'fixture\0%s\n' "${FIXTURE_PATH:-executable}" > "$CARGO_TARGET_DIR/release/codeview"
        fi ;;
    sips|codesign) ;;
    iconutil) touch "${@: -1}" ;;
    lipo) echo "${FIXTURE_ARCH:-arm64}" ;;
    hdiutil) if [[ $1 == create ]]; then touch "${@: -1}"; fi ;;
    curl)
        echo upload >> "$EVENTS"
        [[ $(cat) == 'Authorization: Bearer fixture-token' &&
           ${@: -1} == https://updates.mark-by.ru/api/admin/desktop/releases/codeview/stable/1.2.3/darwin-aarch64 ]]
        echo "${FIXTURE_STATUS:-201}" ;;
    minisign)
        if [[ $1 == -S ]]; then
            [[ $2 == -s && -r $3 && $4 == -t && $5 == *$'\tversion:1.2.3' && $6 == -m && -s $7 && $8 == -x ]]
            printf 'untrusted comment: fixture\nfixture\ntrusted comment: timestamp:0\tversion:%s\nfixture\n' \
                "${FIXTURE_VERSION:-1.2.3}" > "$9"
            exit
        fi
        [[ $1 == -Vq && $2 == -p && $(cat "$3") == 'fixture public key' &&
           $4 == -m && -s $5 && $6 == -x && -s $7 && -z ${FIXTURE_BAD_SIGNATURE:-} ]] ;;
esac
SH
chmod +x "$work/bin/fixture"
for cmd in cargo sips iconutil codesign lipo hdiutil curl minisign git gh; do
    ln -s fixture "$work/bin/$cmd"
done

release() { /bin/bash "$work/project/packaging/macos/release.sh" "$@"; }
release
archive="$CARGO_TARGET_DIR/release/bundle/macos/CodeView.app.tar.gz"
[[ -s $archive.sig ]]
tar -tzf "$archive" | awk '!/^CodeView\.app\// { bad=1 }
    /^CodeView\.app\/Contents\/MacOS\/CodeView$/ { found=1 } END { exit bad || !found }'
original=$(shasum "$archive" "$archive.sig")
for failure in FIXTURE_PATH=/Users/example/project/main.rs FIXTURE_PATH=crates/app/src/main.rs \
    FIXTURE_VERSION=1.2.2 \
    FIXTURE_BAD_SIGNATURE=yes FIXTURE_ARCH=x86_64 \
    'CODEVIEW_UPDATE_ENDPOINT=https://updates.invalid/{{arch}}/{{target}}/{{current_version}}'; do
    (export "$failure"; ! release) || exit 1
    [[ $(shasum "$archive" "$archive.sig") == "$original" ]]
done

unset CODEVIEW_SIGNING_KEY
if release; then exit 1; fi
unset CODEVIEW_UPDATE_ENDPOINT CODEVIEW_UPDATE_PUBLIC_KEY
release --local
[[ ! -e $EVENTS ]]
release --publish
[[ $(<"$EVENTS") == $'create\nupload\nedit' ]]
if FIXTURE_TAG=existing release --publish; then exit 1; fi
if FIXTURE_DRAFT=42 release --publish; then exit 1; fi
if FIXTURE_STATUS=409 release --publish; then exit 1; fi
[[ $(<"$EVENTS") == $'create\nupload\nedit\ncreate\nupload' ]]
export CARGO_TARGET_DIR="$work/plain"
release
[[ -d $CARGO_TARGET_DIR/release/bundle/macos/CodeView.app &&
   ! -e $CARGO_TARGET_DIR/release/bundle/macos/CodeView.app.tar.gz ]]
