//! The link sheet's web address: typed or pasted, then named like any other link.

use bagel_core::links;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AppContext as _, Context, Div, Entity, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, px,
};

use super::LinkSheet;
use crate::theme::BagelTheme;
use crate::ui;

impl LinkSheet {
    pub(super) fn address_field(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Subscription) {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder("Or paste a web address"));
        let sub = cx.subscribe_in(&field, window, |this, _, e: &InputEvent, window, cx| {
            if matches!(e, InputEvent::PressEnter { .. }) {
                this.take_address(window, cx);
            }
        });
        (field, sub)
    }

    pub(super) fn address_row(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .child(div().flex_1().min_w_0().child(Input::new(&self.address)))
            .child(
                ui::button("link-address", Some("link"), "Link page", t)
                    .on_click(cx.listener(|this, _, window, cx| this.take_address(window, cx))),
            )
    }

    fn take_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match links::web_address(&self.address.read(cx).value()) {
            Ok(url) => self.name_step(links::WEB, url.into(), None, None, window, cx),
            Err(e) => {
                self.problem = Some(e.into());
                cx.notify();
            }
        }
    }
}
