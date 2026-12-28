use super::parser::{MarkupParser, Run};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Markup(pub Vec<Run>);

impl Markup {
    pub fn parse(body: &str) -> Self {
        Self(MarkupParser::new(body).parse())
    }

    /// `text` as it is, unstyled: a `<` in it stays a `<`.
    pub fn plain(text: &str) -> Self {
        if text.is_empty() {
            return Self::default();
        }
        Self(vec![Run {
            words: text.into(),
            style: None,
        }])
    }

    pub fn into_runs(self) -> Vec<Run> {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_keeps_its_angle_brackets() {
        let markup = Markup::plain("a <b>b</b> & c");
        assert_eq!(
            markup.into_runs(),
            [Run {
                words: "a <b>b</b> & c".into(),
                style: None,
            }]
        );
    }

    #[test]
    fn plain_empty_text_is_empty() {
        assert_eq!(Markup::plain(""), Markup::parse(""));
    }
}
