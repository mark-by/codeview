use codeview_model::FileId;

use super::*;

fn node(path: &str) -> NodeId {
    NodeId::File(FileId::new(
        codeview_model::RootId::from_uuid("00000000-0000-0000-0000-000000000000".parse().unwrap()),
        path.parse().unwrap(),
    ))
}

#[test]
fn path_ranks_match_wasm_for_case_digits_and_collision_permutations() {
    // key-probe.cjs: flatA, flatB, collisionsA, collisionsB без записи корня.
    for (paths, expected) in [
        (
            ["z.rs", "img10.rs", "img2.rs", "B.rs", "a.rs"].as_slice(),
            [[4, 4], [3, 2], [2, 3], [1, 0], [0, 1]].as_slice(),
        ),
        (
            ["img2.rs", "a.rs", "B.rs", "img10.rs", "z.rs"].as_slice(),
            [[2, 3], [0, 1], [1, 0], [3, 2], [4, 4]].as_slice(),
        ),
        (
            ["A2.rs", "a02.rs", "a2.rs"].as_slice(),
            [[0, 0], [1, 1], [2, 2]].as_slice(),
        ),
        (
            ["a2.rs", "a02.rs", "A2.rs"].as_slice(),
            [[0, 2], [1, 1], [2, 0]].as_slice(),
        ),
    ] {
        let nodes: Vec<_> = paths.iter().map(|path| node(path)).collect();
        let natural = natural(nodes.iter());
        let bytes = bytes(nodes.iter());
        for (node, &[n, b]) in nodes.iter().zip(expected) {
            assert_eq!([natural.get(node), bytes.get(node)], [Some(&n), Some(&b)]);
        }
    }
}

#[test]
fn natural_rank_uses_the_full_path_and_never_parses_digit_runs_as_integers() {
    let paths = [
        "p10/a.rs",
        "p2/z.rs",
        "p2/a/x.rs",
        "v1000000000000000000000000000000.rs",
        "v999999999999999999999999999999.rs",
        "v00.rs",
        "v0.rs",
        "v01.rs",
        "v١.rs",
        "Ä.rs",
        "ä.rs",
    ];
    let mut nodes: Vec<_> = paths.into_iter().map(node).collect();
    let folder = node("p2/x.rs").parent().unwrap();
    nodes.push(NodeId::Folder(folder));
    let ranks = natural(nodes.iter());
    let mut ordered: Vec<_> = nodes.iter().collect();
    ordered.sort_by_key(|&node| ranks.get(node));
    assert_eq!(
        ordered
            .into_iter()
            .map(|node| node.path().as_str())
            .collect::<Vec<_>>(),
        [
            "p2",
            "p2/a/x.rs",
            "p2/z.rs",
            "p10/a.rs",
            "v00.rs",
            "v0.rs",
            "v01.rs",
            "v999999999999999999999999999999.rs",
            "v1000000000000000000000000000000.rs",
            "v١.rs",
            "Ä.rs",
            "ä.rs",
        ]
    );
}
