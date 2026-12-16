use gpui_kit::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, Hsla, Pixels, Point, ShapedLine,
    TextAlign, Window, fill, px,
};

pub(super) struct Frame {
    clip: Bounds<Pixels>,
    height: Pixels,
    marks: Vec<(Bounds<Pixels>, Hsla)>,
    text: Vec<(Bounds<Pixels>, Point<Pixels>, ShapedLine)>,
    controls: Vec<(Bounds<Pixels>, AnyElement)>,
}

impl Frame {
    pub(super) const fn new(clip: Bounds<Pixels>, height: Pixels) -> Self {
        Self {
            clip,
            height,
            marks: Vec::new(),
            text: Vec::new(),
            controls: Vec::new(),
        }
    }

    pub(super) fn clip(&self, bounds: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
        let clip = bounds.intersect(&self.clip);
        (clip.size.width > px(0.) && clip.size.height > px(0.)).then_some(clip)
    }

    pub(super) fn mark(&mut self, bounds: Bounds<Pixels>, ink: Hsla) {
        if let Some(bounds) = self.clip(bounds) {
            self.marks.push((bounds, ink));
        }
    }

    pub(super) fn text(
        &mut self,
        (clip, origin): (Bounds<Pixels>, Point<Pixels>),
        shaped: ShapedLine,
    ) {
        self.text.push((clip, origin, shaped));
    }

    pub(super) fn control(
        &mut self,
        (bounds, mut element): (Bounds<Pixels>, AnyElement),
        (window, cx): (&mut Window, &mut App),
    ) {
        if let Some(clip) = self.clip(bounds) {
            window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                element.prepaint_as_root(
                    bounds.origin,
                    bounds.size.map(AvailableSpace::Definite),
                    window,
                    cx,
                );
            });
            self.controls.push((clip, element));
        }
    }

    pub(super) fn paint(self, window: &mut Window, cx: &mut App) {
        for (bounds, color) in self.marks {
            window.paint_quad(fill(bounds, color));
        }
        for (bounds, origin, shaped) in self.text {
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                if let Err(error) =
                    shaped.paint(origin, self.height, TextAlign::Left, None, window, cx)
                {
                    tracing::debug!(%error, "не удалось нарисовать строку сравнения");
                }
            });
        }
        for (bounds, mut element) in self.controls {
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                element.paint(window, cx);
            });
        }
    }
}
