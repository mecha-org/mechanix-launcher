use super::value::Count;

const FILES: &str = "files";
const ITEMS: &str = "items";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ItemUnit {
    Files,
    #[default]
    Items,
}

impl From<&str> for ItemUnit {
    fn from(name: &str) -> Self {
        match name {
            FILES => Self::Files,
            _ => Self::Items,
        }
    }
}

impl ItemUnit {
    pub fn name(self) -> &'static str {
        match self {
            Self::Files => FILES,
            Self::Items => ITEMS,
        }
    }

    pub fn label(self, items: Count) -> String {
        let processed = items.processed;
        if let Some(total) = items.total {
            return format!("{processed} of {total} {}", self.noun(total.get()));
        }
        if processed > 0 {
            return format!("{processed} {}", self.noun(processed));
        }
        String::new()
    }

    fn noun(self, count: u64) -> &'static str {
        match (self, count) {
            (Self::Files, 1) => "file",
            (Self::Files, _) => "files",
            (Self::Items, 1) => "item",
            (Self::Items, _) => "items",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        assert_eq!(ItemUnit::Files.label(Count::new(4, 20)), "4 of 20 files");
        assert_eq!(ItemUnit::Files.label(Count::new(0, 1)), "0 of 1 file");
        assert_eq!(ItemUnit::Items.label(Count::new(4, 0)), "4 items");
        assert_eq!(ItemUnit::Items.label(Count::new(0, 0)), "");
    }
}
