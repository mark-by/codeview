use std::collections::BTreeMap;

use super::{DependencyTarget, Fixture, TestError, TestExpect, settled};

#[tokio::test]
async fn tsx_graph_keeps_import_statements_and_distinct_rendered_bindings() -> Result<(), TestError>
{
    let fixture = Fixture::new()?;
    fixture.write(
        "src/view.tsx",
        br#"
import Ui, {Widget as Visible, Hidden, type Shape} from "./ui.js";
import type { Other } from "./ui.js";
import * as Parts from "./parts";
import "./style.css";
import "./missing";
export { Widget } from "./barrel";
export { Ui };
// import "./decoy"; <Hidden />
const text = "<Hidden />";
const view = <><div /><Ui></Ui><Visible /><Visible /><Shape /><Other />
    <Unknown /><Parts.Left /><Parts.Right /><Parts.Left /></>;
"#,
    )?;
    for (path, content) in [
        (
            "src/ui.tsx",
            b"export default function Ui() { return <div/>; }".as_slice(),
        ),
        ("src/parts.ts", b"export const Left = 1, Right = 2;"),
        ("src/barrel.ts", b"export const Widget = 1;"),
        ("src/style.css", b"body {}"),
        ("src/decoy.ts", b"export const decoy = 1;"),
        ("src/Unknown.tsx", b"export const Unknown = 1;"),
    ] {
        fixture.write(path, content)?;
    }

    let coordinator = fixture.open().await?;
    let snapshot = settled(&coordinator).await?;
    let file = Fixture::file(&snapshot, "src/view.tsx")?;
    let edges = snapshot
        .graph()
        .files()
        .get(&file)
        .test_expect("TSX file")?;
    let mut resolved = BTreeMap::new();
    for record in edges.edges().values() {
        if let DependencyTarget::Resolved(target) = record.target() {
            *resolved.entry(target.path().as_str()).or_insert(0) += 1;
        }
    }
    assert_eq!(
        resolved,
        BTreeMap::from([
            ("src/barrel.ts", 1),
            ("src/parts.ts", 3),
            ("src/style.css", 1),
            ("src/ui.tsx", 4),
        ])
    );
    assert_eq!(edges.edges().len(), 10);
    coordinator
        .shutdown()
        .await
        .test_expect("workspace shutdown")?;
    Ok(())
}
