use codeview_persistence::CodeZoomLimit;
use gpui_kit::component::{
    ActiveTheme as _, h_flex,
    slider::{Slider, SliderEvent, SliderState},
};
use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, InteractiveElement as _, ParentElement as _,
    Styled as _, Subscription, TestSupportExt as _, Window, div, rems,
};
use num_traits::ToPrimitive as _;

use super::{CodeView, setting_row};

const LABEL: &str = "Max code text size on canvas";

pub(in crate::app::settings) struct ZoomLimitSlider {
    state: Entity<SliderState>,
    _subscription: Subscription,
}

impl ZoomLimitSlider {
    pub(in crate::app::settings) fn new<V: 'static>(
        owner: &Entity<CodeView>,
        zoom: CodeZoomLimit,
        cx: &mut Context<'_, V>,
    ) -> Self {
        let state = cx.new(|_| {
            SliderState::new()
                .min(CodeZoomLimit::MIN.factor())
                .max(CodeZoomLimit::MAX.factor())
                .step(CodeZoomLimit::STEP)
                .default_value(zoom.factor())
        });
        let owner = owner.downgrade();
        let subscription = cx.subscribe(&state, move |_, _, event, cx| {
            if let SliderEvent::Change(value) = event
                && let Some(zoom) = (value.end() / CodeZoomLimit::STEP)
                    .round()
                    .to_u8()
                    .and_then(CodeZoomLimit::from_tenths)
                && let Some(owner) = owner.upgrade()
            {
                owner.update(cx, |view, cx| {
                    if view.preferences.appearance.maximum_code_zoom != zoom {
                        view.preferences.appearance.maximum_code_zoom = zoom;
                        view.apply_maximum_code_zoom(cx);
                        view.save_preferences(cx);
                    }
                });
            }
        });
        Self {
            state,
            _subscription: subscription,
        }
    }

    pub(in crate::app::settings) fn sync(
        &self,
        zoom: CodeZoomLimit,
        (window, cx): (&mut Window, &mut App),
    ) {
        let zoom = zoom.factor();
        if self.state.read(cx).value().end().to_bits() != zoom.to_bits() {
            self.state
                .update(cx, |slider, cx| slider.set_value(zoom, window, cx));
        }
    }

    pub(super) fn row(&self, zoom: CodeZoomLimit, cx: &App) -> Div {
        let zoom = zoom.factor();
        let slider = h_flex()
            .w(rems(12.))
            .gap_3()
            .child(
                div()
                    .id("appearance-maximum-code-text-size")
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .child(Slider::new(&self.state).accessibility_label(LABEL)),
            )
            .child(
                div()
                    .flex_none()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("{zoom:.1}×")),
            );
        setting_row(LABEL, slider, cx)
    }
}
