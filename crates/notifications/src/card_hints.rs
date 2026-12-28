//! What a card draws because of its hints: "Critical" over the title.

use mecha_wayland::mechanix_widgets as mw;
use mecha_wayland::prelude::*;

use crate::hints::{Hints, Urgency};
use crate::style::text;

const CRITICAL: &str = "Critical";

pub struct CardHintsBuilder {
    pub hints: Hints,
}

pub struct CardHints;

pub struct UpdateHints(pub Hints);
impl Event for UpdateHints {}

impl Build for CardHintsBuilder {
    type Widget = CardHints;
}

impl Widget for CardHints {
    type Builder = CardHintsBuilder;

    fn build(b: CardHintsBuilder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        s.component_mut::<LayoutStyle>(me).unwrap().display = label_display(b.hints.urgency);
        s.spawn(
            me,
            mw::text(CRITICAL)
                .variant(text::CRITICAL.variant)
                .color(text::CRITICAL.color),
        );

        s.on::<UpdateHints>(me, |ctx, e| {
            ctx.set_display(label_display(e.0.urgency));
        });

        CardHints
    }
}

fn label_display(urgency: Urgency) -> Display {
    match urgency {
        Urgency::LOW | Urgency::NORMAL => Display::Hidden,
        Urgency::CRITICAL => Display::Flex,
    }
}

#[cfg(test)]
mod tests {
    use screen::Screen;

    use super::*;
    use crate::Notifications;
    use crate::notify::{Notification, Notify, append_notifications};
    use crate::tests::responsive;

    fn post(app: &mut App, replaces_id: Option<u32>, hints: Option<Hints>) -> u32 {
        let notification = Notification {
            app_name: "Files".into(),
            summary: "Drive not responding".into(),
            hints,
            ..Default::default()
        };
        let notify = Notify {
            replaces_id,
            notification,
        };
        let id = append_notifications(app, &notify);
        app.tick();
        app.tick();
        id
    }

    fn label_height(app: &mut App) -> f32 {
        let (label, _) = app.widgets::<CardHints>().next().expect("no hints");
        let layout = app.component::<ComputedLayout>(label).unwrap();
        layout.rect.height()
    }

    #[test]
    fn only_a_critical_card_is_labelled_and_updates_change_it() {
        let mut app = responsive::app();
        let size = LayoutStyle::default().size(px(393.0), px(620.0));
        let window = app.spawn(app.root(), window().layout(size)).id();
        Notifications.build(&mut app, window);
        let critical = Hints {
            urgency: Urgency::CRITICAL,
            ..Default::default()
        };

        let id = post(&mut app, None, None);
        assert_eq!(label_height(&mut app), 0.0, "no hints");

        post(&mut app, Some(id), Some(critical));
        assert!(label_height(&mut app) > 0.0, "critical");

        post(&mut app, Some(id), Some(Hints::default()));
        assert_eq!(label_height(&mut app), 0.0, "normal again");
    }
}
