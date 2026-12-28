use mecha_wayland::dbus::Value;

use super::action::ProgressAction;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ActionSet([Option<ProgressAction>; ProgressAction::ALL.len()]);

impl ActionSet {
    pub fn parse(items: &[Value]) -> Self {
        let mut actions = Self::default();
        for item in items {
            let Value::Str(name) = item else {
                continue;
            };
            let Some(action) = ProgressAction::parse(name) else {
                continue;
            };
            actions.add(action);
        }
        actions
    }

    pub fn value(&self) -> Value {
        let names: Vec<&str> = self.iter().map(ProgressAction::name).collect();
        Value::from(names)
    }

    pub fn iter(&self) -> impl Iterator<Item = ProgressAction> {
        self.0.iter().flatten().copied()
    }

    pub fn is_empty(&self) -> bool {
        self.iter().next().is_none()
    }

    fn add(&mut self, action: ProgressAction) {
        if self.0.contains(&Some(action)) {
            return;
        }
        let Some(free) = self.0.iter_mut().find(|slot| slot.is_none()) else {
            return;
        };
        *free = Some(action);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_and_repeated_actions_are_skipped() {
        let sent = ["pause", "shred", "cancel", "pause"].map(Value::from);
        let actions: Vec<_> = ActionSet::parse(&sent).iter().collect();
        assert_eq!(actions, [ProgressAction::Pause, ProgressAction::Cancel]);
    }

    #[test]
    fn no_actions_is_still_an_array_of_strings() {
        let none = ActionSet::default();
        assert!(none.is_empty());
        assert_eq!(none.value().signature().as_str(), "as");
    }
}
