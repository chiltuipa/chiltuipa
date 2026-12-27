/// Which page opens first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Start {
    #[default]
    Home,
    Albums,
}

impl Start {
    pub fn name(self) -> &'static str {
        match self {
            Start::Home => "home",
            Start::Albums => "albums",
        }
    }

    pub fn parse(text: &str) -> Option<Start> {
        [Start::Home, Start::Albums]
            .into_iter()
            .find(|s| s.name() == text.trim().to_ascii_lowercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_page_is_named_and_read_back() {
        assert_eq!(Start::default(), Start::Home);
        for start in [Start::Home, Start::Albums] {
            assert_eq!(Start::parse(start.name()), Some(start));
        }
        assert_eq!(Start::parse(" Albums "), Some(Start::Albums));
        for other in ["left", "last", ""] {
            assert_eq!(Start::parse(other), None, "{other}");
        }
    }
}
