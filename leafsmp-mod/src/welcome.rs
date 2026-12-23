//! The one line a player gets on joining, and the short guide behind `/leaf`.
use super::*;

/// The join line: name, season, hearts, one pointer. Plain words, no symbols.
pub(super) fn join_line(name: &str, season: &str, hearts: i32) -> String {
    format!("Hey {name}, you're {season} with {hearts} hearts. Type /leaf if you get stuck.")
}

impl Leaf {
    /// Sent once from `player_joined`. A player who is out gets that message instead.
    pub(super) fn welcome_chat(&self, p: &Player) {
        if self.is_out(&p.id) {
            self.ghost_message(&p.id);
            return;
        }
        players::tell(&p.id, &join_line(&p.name, &title(self.season(&p.id)), self.shards(&p.id)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_join_line_is_short_and_plain() {
        let l = join_line("Ann", "Winter", 10);
        assert_eq!(l, "Hey Ann, you're Winter with 10 hearts. Type /leaf if you get stuck.");
        assert!(l.len() < 80);
        for bad in ["\u{2618}", "%", "Tutorial complete", "Let's get started", "registry", "Welcome to"] {
            assert!(!l.contains(bad), "{bad}");
        }
    }
}
