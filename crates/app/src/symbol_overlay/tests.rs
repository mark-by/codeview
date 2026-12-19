use codeview_canvas::SourceExcerpt;
use codeview_model::RootId;

use super::{FileId, LineTargets, TargetPresentation};

#[test]
fn wrapped_targets_are_shared_only_within_the_same_file_and_line() -> anyhow::Result<()> {
    let file = FileId::new(RootId::new(), "a.rs".parse()?);
    let other = FileId::new(RootId::new(), "a.rs".parse()?);
    let source = SourceExcerpt::new("first_name\nsecond_name\n");
    let mut targets = LineTargets::default();
    let mut prepared = Vec::new();
    let mut render = |file: &FileId, row, visible| {
        let line = source.lines().get(row).expect("исходная строка");
        let offset = source.line_offset(row).expect("начало строки");
        let hits =
            targets
                .for_line(file, offset)
                .visible((file, line, offset, visible), |target| {
                    prepared.push(target.name().to_owned());
                    Some(TargetPresentation::new(target, false))
                });
        let [hit] = hits.as_slice() else {
            panic!("Ожидалась одна цель выбора");
        };
        assert_eq!(hit.target.target.id().file(), file);
        assert_eq!(hit.target.target.offset().get() as usize, offset);
    };

    render(&file, 0, 0..3);
    render(&file, 0, 3..6);
    render(&file, 1, 0..3);
    render(&other, 1, 3..6);

    assert_eq!(prepared, ["first_name", "second_name", "second_name"]);
    Ok(())
}
