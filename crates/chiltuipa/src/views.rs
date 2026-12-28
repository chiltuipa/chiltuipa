//! How the home page is drawn: covers on shelves, or the plain list of lines.
//! This is the terminal frontend's own choice, not Chilpa's (Chilpa's Home has
//! cards and a compact grid per section: see `chilpa_chiltuipa_home::Section`); it is
//! kept in chiltuipa's own config as `ui.home.view`, never in Chilpa's settings.

/// Covers on shelves, or plain compact lines (what a screen reader gets).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Shelves,
    Lines,
}

impl View {
    pub const ALL: [View; 2] = [View::Shelves, View::Lines];

    pub fn name(self) -> &'static str {
        match self {
            View::Shelves => "shelves",
            View::Lines => "lines",
        }
    }

    /// The view a text names; none for any other text.
    pub fn parse(text: &str) -> Option<View> {
        View::ALL.into_iter().find(|v| v.name() == text.trim().to_ascii_lowercase())
    }

    /// The view one key press switches to.
    pub fn next(self) -> View {
        match self {
            View::Shelves => View::Lines,
            View::Lines => View::Shelves,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_key_cycles_the_two_views() {
        let mut v = View::default();
        let seen: Vec<View> = (0..3).map(|_| { v = v.next(); v }).collect();
        assert_eq!(seen, [View::Lines, View::Shelves, View::Lines]);
    }

    #[test]
    fn a_name_is_read_whatever_its_case_and_nothing_else_is() {
        assert_eq!(View::parse(" Lines "), Some(View::Lines));
        assert_eq!(View::parse("SHELVES"), Some(View::Shelves));
        for other in ["columns", "", "sideways"] {
            assert_eq!(View::parse(other), None, "{other}");
        }
    }
}
