use codeview_model::DependencyKind;

use super::{DependencyTarget, Fixture, TestError, TestExpect, settled};

#[tokio::test]
async fn links_static_resources_without_matching_data_or_dynamic_paths() -> Result<(), TestError> {
    let fixture = Fixture::new()?;
    let shell = br#""$LATE" "./decoy.py"
LATE=python3
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PYTHON="${OVERRIDE:-python3}"
source "./load.sh"
. "./load.sh"
MODE=1 "${HERE}/task.sh"
if "$PYTHON" "${HERE}/run.py"; then
    python3 "${HERE}/run.py"
fi
# ./decoy.sh
echo "./decoy.sh"
cat <<'EOF'
./decoy.sh
EOF
"${MISSING}/decoy.sh"
"${HERE}/d*.sh"
'${HERE}/decoy.sh'
python3 -m "decoy.py"
echo "${HERE}/decoy.py"
OTHER=python3
OTHER=echo
"$OTHER" "./decoy.py"
ROOT="$(cd "$(dirname "$0")" && pwd)"
ROOT="./elsewhere"
"$ROOT/decoy.sh"
"#;
    let html = br#"<!-- <script src="decoy.js"></script> -->
<div data-src="decoy.js" title="<script src='decoy.js'>"></div>
<script>const text = '<script src="decoy.js">';</script>
<script src="//example.test/decoy.js"></script>
<script type="application/json" src="decoy.js"></script>
<SCRIPT TYPE="module" SRC="/src/entry.ts?dev"></SCRIPT>
"#;
    let config = br#"{
  // Root project references only.
  "references": [{"path":"./tsconfig.app.json"}, {"path":"./sub"},],
  "other": {"references": [{"path":"./tsconfig.decoy.json"}]},
  "notReferences": [{"path":"./tsconfig.decoy.json"}]
}"#;
    let js = br#"
import "./regular.js";
const actual = fileURLToPath(new URL('../data/input.json', import.meta.url));
new URL('../data/input.json', import.meta.url);
new URL('./only-types.js', import.meta.url);
// new URL('./decoy.js', import.meta.url)
const text = "new URL('./decoy.js', import.meta.url)";
new URL('./decoy.js', other.url);
new URL(`./${name}.js`, import.meta.url);
new URL('https://example.test/decoy.js', import.meta.url);
other.URL('./decoy.js', import.meta.url);
new URL('../../../decoy.js', import.meta.url);
"#;
    for (path, content) in [
        ("bin/build.sh", shell.as_slice()),
        ("web/pages/page.html", html.as_slice()),
        ("web/tsconfig.json", config.as_slice()),
        ("web/main.mjs", js.as_slice()),
        ("web/settings.json", config.as_slice()),
    ] {
        fixture.write(path, content)?;
    }
    for path in [
        "bin/load.sh",
        "bin/task.sh",
        "bin/run.py",
        "bin/decoy.sh",
        "bin/decoy.py",
        "web/src/entry.ts",
        "web/package.json",
        "src/entry.ts",
        "web/decoy.js",
        "web/regular.js",
        "web/only-types.ts",
        "web/tsconfig.app.json",
        "web/sub/tsconfig.json",
        "web/tsconfig.decoy.json",
        "data/input.json",
    ] {
        fixture.write(path, b"")?;
    }
    let workspace = fixture.open().await?;
    let snapshot = settled(&workspace).await?;
    use DependencyKind::{Import, Include, Reference};
    for (source, expected) in [
        (
            "bin/build.sh",
            &[
                ("bin/load.sh", Include),
                ("bin/load.sh", Include),
                ("bin/run.py", Reference),
                ("bin/run.py", Reference),
                ("bin/task.sh", Reference),
            ][..],
        ),
        ("web/pages/page.html", &[("web/src/entry.ts", Import)][..]),
        (
            "web/tsconfig.json",
            &[
                ("web/sub/tsconfig.json", Reference),
                ("web/tsconfig.app.json", Reference),
            ][..],
        ),
        (
            "web/main.mjs",
            &[
                ("data/input.json", Reference),
                ("data/input.json", Reference),
                ("web/regular.js", Import),
            ][..],
        ),
        ("web/settings.json", &[][..]),
    ] {
        let file = Fixture::file(&snapshot, source)?;
        let mut actual: Vec<_> = snapshot
            .graph()
            .files()
            .get(&file)
            .into_iter()
            .flat_map(|file| file.edges().values())
            .filter_map(|record| match record.target() {
                DependencyTarget::Resolved(target) => Some((target.path().as_str(), record.kind())),
                DependencyTarget::Unresolved | DependencyTarget::External => None,
            })
            .collect();
        actual.sort_by_key(|row| row.0);
        assert_eq!(actual, expected, "{source}");
    }
    workspace
        .shutdown()
        .await
        .test_expect("workspace должен завершиться")
}
