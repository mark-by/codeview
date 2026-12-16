#!/bin/bash
set -euo pipefail

# Cargo также вызывает rustc без пакета, чтобы узнать параметры компилятора.
case ${CARGO_MANIFEST_DIR:-} in
    "$PWD"/crates/*) package=${CARGO_MANIFEST_DIR#"$PWD"/} ;;
    *) exec "$@" ;;
esac

# Одинаковые имена мешают rustc разрешать модули. Каждому файлу нужен свой номер.
index=0
while IFS= read -r -d '' source; do
    index=$((index + 1))
    set -- "$@" "--remap-path-prefix=$source=CodeView-$index"
done < <(find "$package/src" -type f -name '*.rs' -print0 | LC_ALL=C sort -z)
exec "$@"
