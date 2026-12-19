use std::ops::Range;

use super::SyntaxClass;

// Младшие биты хранят класс. Старшие биты хранят байтовое смещение.
const CLASS_BITS: u32 = 4;
const CLASS_MASK: u8 = (1 << CLASS_BITS) - 1;
const MAX_OFFSET: u32 = u32::MAX >> CLASS_BITS;

#[derive(Debug)]
pub(super) enum Boundaries {
    Packed(Box<[u32]>),
    Wide(Box<[usize]>, Box<[SyntaxClass]>),
}

impl Boundaries {
    pub(super) fn new(offsets: Vec<usize>, classes: Vec<SyntaxClass>) -> Self {
        let packed = offsets
            .iter()
            .zip(&classes)
            .map(|(&offset, &class)| pack(offset, class))
            .collect::<Option<Box<[_]>>>();
        packed.map_or_else(|| Self::Wide(offsets.into(), classes.into()), Self::Packed)
    }

    pub(super) fn offset(&self, index: usize) -> Option<usize> {
        match self {
            Self::Packed(packed) => Some((packed.get(index)? >> CLASS_BITS) as usize),
            Self::Wide(offsets, _) => offsets.get(index).copied(),
        }
    }

    pub(super) fn slice(&self, range: Range<usize>) -> Bounds<'_> {
        match self {
            Self::Packed(packed) => Bounds::Packed(packed.get(range).unwrap_or_default()),
            Self::Wide(offsets, classes) => Bounds::Wide(
                offsets.get(range.clone()).unwrap_or_default(),
                classes.get(range).unwrap_or_default(),
            ),
        }
    }
}

fn pack(offset: usize, class: SyntaxClass) -> Option<u32> {
    let offset = u32::try_from(offset).ok()?;
    let class = class.index();
    (offset <= MAX_OFFSET && class <= CLASS_MASK)
        .then_some((offset << CLASS_BITS) | u32::from(class))
}

#[derive(Clone, Debug)]
pub(super) enum Bounds<'a> {
    Packed(&'a [u32]),
    Wide(&'a [usize], &'a [SyntaxClass]),
}

impl Bounds<'_> {
    pub(super) const fn len(&self) -> usize {
        match self {
            Self::Packed(packed) => packed.len(),
            Self::Wide(offsets, _) => offsets.len(),
        }
    }

    pub(super) fn next(&mut self) -> Option<(usize, SyntaxClass)> {
        match self {
            Self::Packed(packed) => {
                let (&entry, rest) = packed.split_first()?;
                *packed = rest;
                let class = entry.to_le_bytes()[0] & CLASS_MASK;
                Some(((entry >> CLASS_BITS) as usize, SyntaxClass(class)))
            }
            Self::Wide(offsets, classes) => {
                let (&end, tail) = offsets.split_first()?;
                let (&class, rest) = classes.split_first()?;
                *offsets = tail;
                *classes = rest;
                Some((end, class))
            }
        }
    }
}

#[derive(Debug)]
pub(super) enum LineStarts {
    Compact(Box<[u32]>),
    Wide(Box<[usize]>),
}

impl LineStarts {
    pub(super) fn new(starts: Vec<usize>) -> Self {
        starts
            .iter()
            .copied()
            .map(u32::try_from)
            .collect::<Result<_, _>>()
            .map_or_else(|_| Self::Wide(starts.into()), Self::Compact)
    }

    pub(super) fn range(&self, index: usize) -> Option<Range<usize>> {
        match self {
            Self::Compact(starts) => {
                let &[start, end] = starts.get(index..)?.first_chunk()?;
                Some(start as usize..end as usize)
            }
            Self::Wide(starts) => {
                let &[start, end] = starts.get(index..)?.first_chunk()?;
                Some(start..end)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Boundaries, MAX_OFFSET, SyntaxClass};

    #[test]
    fn boundaries_keep_full_offsets_and_classes_at_encoding_limits() {
        for (offset, class) in [
            (MAX_OFFSET as usize, SyntaxClass(15)),
            (MAX_OFFSET as usize + 1, SyntaxClass(8)),
            (123, SyntaxClass(u8::MAX)),
        ] {
            let table = Boundaries::new(vec![0, offset], vec![SyntaxClass::PLAIN, class]);

            assert_eq!(table.offset(1), Some(offset));
            assert_eq!(table.slice(1..2).next(), Some((offset, class)));
        }
    }
}
