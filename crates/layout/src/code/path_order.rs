use std::collections::BTreeMap;

use codeview_graph::NodeId;

pub(super) type PathRanks<'a> = BTreeMap<&'a NodeId, usize>;

pub(super) fn natural<'a>(nodes: impl Iterator<Item = &'a NodeId>) -> PathRanks<'a> {
    let mut order: Vec<_> = nodes.collect();
    // Стабильная сортировка сохраняет порядок входа при совпадении ключей.
    order.sort_by_cached_key(|node| natural_key(path(node)));
    inverse(order)
}

pub(super) fn bytes<'a>(nodes: impl Iterator<Item = &'a NodeId>) -> PathRanks<'a> {
    let mut order: Vec<_> = nodes.collect();
    order.sort_by_key(|&node| path(node).as_bytes());
    inverse(order)
}

fn inverse(nodes: Vec<&NodeId>) -> PathRanks<'_> {
    nodes
        .into_iter()
        .enumerate()
        .map(|(rank, node)| (node, rank))
        .collect()
}

fn path(node: &NodeId) -> &str {
    match node {
        NodeId::File(file) => file.path().as_str(),
        NodeId::Folder(folder) => folder.path().as_str(),
    }
}

fn natural_key(path: &str) -> Vec<u8> {
    let mut key = Vec::with_capacity(path.len());
    let mut rest = path.as_bytes();
    while let Some((&first, tail)) = rest.split_first() {
        if first.is_ascii_digit() {
            let end = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
            let (digits, tail) = rest.split_at(end);
            let zeros = digits.iter().take_while(|&&byte| byte == b'0').count();
            let (_, significant) = digits.split_at(zeros.min(end.saturating_sub(1)));
            // f6580: маркер, длина big-endian, значащие цифры. Разрядность
            // usize вместо u32 сохраняет порядок и не сужает длину.
            key.push(b'0');
            key.extend_from_slice(&significant.len().to_be_bytes());
            key.extend_from_slice(significant);
            rest = tail;
        } else {
            key.push(first.to_ascii_lowercase());
            rest = tail;
        }
    }
    key
}

#[cfg(test)]
mod tests;
