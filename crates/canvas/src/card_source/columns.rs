use super::{EDIT_ROW, EDIT_WIDTH, edit_size};
use codeview_layout::Extent;
use num_traits::AsPrimitive;

pub(in crate::canvas) struct RowBudget(usize);

impl RowBudget {
    pub(crate) fn for_project(lengths: impl ExactSizeIterator<Item = usize>) -> Self {
        let files = lengths.len().max(1);
        let lines = lengths.fold(0_usize, usize::saturating_add);
        let typical = lines.div_ceil(files).saturating_mul(4);
        // Высота проекции без промежутков: H² = площадь карточек / целевое Ш:В.
        let height =
            (AsPrimitive::<f64>::as_(lines) * f64::from(EDIT_WIDTH) / (EDIT_ROW * 1.65)).sqrt();
        Self(typical.max(AsPrimitive::<usize>::as_(height.ceil())).max(1))
    }

    pub(crate) fn extent(&self, lines: usize) -> Extent {
        let count = lines.div_ceil(self.0).max(1);
        let width = EDIT_WIDTH.saturating_mul(u32::try_from(count).unwrap_or(u32::MAX));
        edit_size(lines.div_ceil(count), width)
    }
}

#[derive(Clone, Copy)]
pub(in crate::canvas) struct EditColumns {
    count: usize,
    rows: std::num::NonZeroUsize,
}

impl EditColumns {
    pub(crate) fn from_width(lines: usize, world_width: f32) -> Self {
        let count =
            AsPrimitive::<usize>::as_((world_width / AsPrimitive::<f32>::as_(EDIT_WIDTH)).round())
                .max(1);
        Self {
            count,
            rows: std::num::NonZeroUsize::new(lines.div_ceil(count))
                .unwrap_or(std::num::NonZeroUsize::MIN),
        }
    }

    pub(crate) const fn count(self) -> usize {
        self.count
    }

    pub(crate) const fn rows(self) -> usize {
        self.rows.get()
    }

    pub(crate) fn position(self, logical: usize) -> (usize, usize) {
        (logical / self.rows, logical % self.rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_area_prevents_unnecessary_columns_for_an_ordinary_module() {
        let mut lengths = vec![100; 500];
        lengths.push(1000);
        let budget = RowBudget::for_project(lengths.into_iter());
        assert_eq!(budget.extent(1000), edit_size(1000, EDIT_WIDTH));
    }
}
