//! The chat filter: one word list for game chat, Discord to game and game to Discord, plus a second list of
//! severe words the Discord bridge deletes. Text is normalised first (leetspeak, repeated letters, spacing and
//! punctuation) and matched against the lists, short words only as whole words.

use std::collections::HashSet;

/// Words up to this long match only as whole words unless the list says otherwise.
const WHOLE_WORD_MAX: usize = 5;
/// Endings a whole-word match tolerates (`fucking`, `asses`), so short words still catch their forms.
const SUFFIXES: [&str; 11] = [
    "s", "es", "ed", "er", "ers", "ing", "head", "heads", "face", "hole", "holes",
];

#[derive(Clone, Debug)]
struct Word {
    /// The word as (letter, count) runs.
    runs: Vec<(char, usize)>,
    whole: bool,
    /// The list entry, for logs.
    text: String,
}

/// What a check found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Verdict {
    /// The text with every match replaced by `***`.
    pub text: String,
    /// Entries of the censor list that matched.
    pub censored: Vec<String>,
    /// Entries of the block list that matched.
    pub blocked: Vec<String>,
}

impl Verdict {
    pub fn changed(&self) -> bool {
        !self.censored.is_empty() || !self.blocked.is_empty()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Filter {
    censor: Vec<Word>,
    block: Vec<Word>,
    pub censor_lines: Vec<String>,
    pub block_lines: Vec<String>,
}

/// One normalised character and the bytes of the original text it came from.
#[derive(Clone, Copy)]
struct Ch {
    c: char,
    start: usize,
    end: usize,
}

fn fold(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => 'a',
        'è' | 'é' | 'ê' | 'ë' | 'ē' => 'e',
        'ì' | 'í' | 'î' | 'ï' | 'ī' => 'i',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' => 'o',
        'ù' | 'ú' | 'û' | 'ü' | 'ū' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        'ý' | 'ÿ' => 'y',
        other => other,
    }
}

/// Digits that stand for a letter.
fn leet_digit(c: char) -> Option<char> {
    Some(match c {
        '0' => 'o',
        '1' => 'i',
        '3' => 'e',
        '4' => 'a',
        '5' => 's',
        '7' => 't',
        '8' => 'b',
        _ => return None,
    })
}

/// Symbols that stand for a letter inside a word.
fn leet_symbol(c: char) -> Option<char> {
    Some(match c {
        '@' => 'a',
        '$' => 's',
        '!' => 'i',
        '+' => 't',
        '|' => 'i',
        _ => return None,
    })
}

fn runs_of(chars: &[Ch]) -> Vec<(char, usize, usize, usize)> {
    // (letter, count, first original byte, last original byte end)
    let mut runs: Vec<(char, usize, usize, usize)> = Vec::new();
    for ch in chars {
        match runs.last_mut() {
            Some(r) if r.0 == ch.c => {
                r.1 += 1;
                r.3 = ch.end;
            }
            _ => runs.push((ch.c, 1, ch.start, ch.end)),
        }
    }
    runs
}

fn parse_word(line: &str) -> Option<Word> {
    let line = line.split('#').next().unwrap_or("").trim().to_lowercase();
    if line.is_empty() {
        return None;
    }
    let (force, body) = match line.chars().next() {
        Some('=') => (Some(true), &line[1..]),
        Some('~') => (Some(false), &line[1..]),
        _ => (None, &line[..]),
    };
    let letters: Vec<char> = body.chars().filter(|c| c.is_alphanumeric()).collect();
    if letters.is_empty() {
        return None;
    }
    let whole = force.unwrap_or(letters.len() <= WHOLE_WORD_MAX);
    let mut runs: Vec<(char, usize)> = Vec::new();
    for c in letters.iter().copied() {
        match runs.last_mut() {
            Some(r) if r.0 == c => r.1 += 1,
            _ => runs.push((c, 1)),
        }
    }
    Some(Word {
        runs,
        whole,
        text: letters.into_iter().collect(),
    })
}

fn parse_list(text: &str) -> (Vec<Word>, Vec<String>) {
    let mut words = Vec::new();
    let mut lines = Vec::new();
    for line in text.lines() {
        if let Some(w) = parse_word(line) {
            lines.push(line.split('#').next().unwrap_or("").trim().to_owned());
            words.push(w);
        }
    }
    (words, lines)
}

impl Filter {
    pub fn new(censor: &str, block: &str) -> Self {
        let (censor, censor_lines) = parse_list(censor);
        let (block, block_lines) = parse_list(block);
        Self {
            censor,
            block,
            censor_lines,
            block_lines,
        }
    }

    /// Checks `text`: censors every match in both lists.
    pub fn check(&self, text: &str) -> Verdict {
        let mut spans: Vec<(usize, usize)> = Vec::new();
        let mut verdict = Verdict::default();
        let groups = groups(text);
        for (list, found) in [
            (&self.censor, &mut verdict.censored),
            (&self.block, &mut verdict.blocked),
        ] {
            for group in &groups {
                for word in list {
                    if let Some(span) = find(group, word) {
                        spans.push(span);
                        if !found.contains(&word.text) {
                            found.push(word.text.clone());
                        }
                    }
                }
            }
        }
        if spans.is_empty() {
            verdict.text = text.to_owned();
            return verdict;
        }
        spans.sort();
        let mut merged: Vec<(usize, usize)> = Vec::new();
        for (s, e) in spans {
            match merged.last_mut() {
                Some(last) if s <= last.1 => last.1 = last.1.max(e),
                _ => merged.push((s, e)),
            }
        }
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        for (s, e) in merged {
            out.push_str(&text[at..s]);
            out.push_str("***");
            at = e;
        }
        out.push_str(&text[at..]);
        verdict.text = out;
        verdict
    }
}

/// Every normalised candidate word of `text`: each is a run of characters with their original byte spans.
fn groups(text: &str) -> Vec<Vec<Ch>> {
    let mut all: Vec<Vec<Ch>> = Vec::new();
    let mut seen: HashSet<(Vec<(char, usize)>, bool)> = HashSet::new();
    let mut add = |g: Vec<Ch>| {
        if g.is_empty() {
            return;
        }
        let key = (g.iter().map(|c| (c.c, c.start)).collect::<Vec<_>>(), true);
        if seen.insert(key) {
            all.push(g);
        }
    };
    for edges_are_punctuation in [false, true] {
        // View 1: tokens split at anything that is not a letter, digit or leet symbol; runs of single letters
        // ("f u c k", "f.u.c.k") join into one word.
        let mut tokens: Vec<Vec<Ch>> = Vec::new();
        let mut token_chars: Vec<(char, usize, usize)> = Vec::new();
        let flush = |chars: &mut Vec<(char, usize, usize)>, tokens: &mut Vec<Vec<Ch>>| {
            if !chars.is_empty() {
                tokens.push(normalise(chars, edges_are_punctuation));
                chars.clear();
            }
        };
        for (i, c) in text.char_indices() {
            let end = i + c.len_utf8();
            if c.is_alphanumeric() || leet_symbol(c).is_some() {
                token_chars.push((c, i, end));
            } else {
                flush(&mut token_chars, &mut tokens);
                tokens.push(Vec::new()); // a boundary
            }
        }
        flush(&mut token_chars, &mut tokens);
        let mut i = 0;
        while i < tokens.len() {
            if tokens[i].is_empty() {
                i += 1;
                continue;
            }
            if tokens[i].len() == 1 {
                // A run of single letters, boundaries between them skipped.
                let mut j = i;
                let mut joined: Vec<Ch> = Vec::new();
                let mut count = 0;
                while j < tokens.len() {
                    if tokens[j].is_empty() {
                        j += 1;
                        continue;
                    }
                    if tokens[j].len() != 1 {
                        break;
                    }
                    joined.push(tokens[j][0]);
                    count += 1;
                    j += 1;
                }
                if count >= 3 {
                    add(joined);
                }
                for t in &tokens[i..j] {
                    if !t.is_empty() {
                        add(t.clone());
                    }
                }
                i = j;
            } else {
                add(tokens[i].clone());
                i += 1;
            }
        }
        // View 2: tokens split at whitespace only, punctuation squashed out ("fu.ck", "f_u_c_k").
        let mut chars: Vec<(char, usize, usize)> = Vec::new();
        for (i, c) in text.char_indices() {
            if c.is_whitespace() {
                if !chars.is_empty() {
                    add(squash(&chars, edges_are_punctuation));
                    chars.clear();
                }
            } else {
                chars.push((c, i, i + c.len_utf8()));
            }
        }
        if !chars.is_empty() {
            add(squash(&chars, edges_are_punctuation));
        }
    }
    all
}

/// Leet and accent folding of one token. With `edges_are_punctuation`, leet symbols at either end of the
/// token are dropped (`shit!`) rather than read as letters (`a$$`).
fn normalise(chars: &[(char, usize, usize)], edges_are_punctuation: bool) -> Vec<Ch> {
    let first = chars.iter().position(|(c, _, _)| !leet_symbol(*c).is_some());
    let last = chars.iter().rposition(|(c, _, _)| !leet_symbol(*c).is_some());
    let mut out = Vec::new();
    for (k, &(c, start, end)) in chars.iter().enumerate() {
        let inside = matches!((first, last), (Some(f), Some(l)) if k > f && k < l);
        let mapped = if c.is_alphabetic() {
            Some(fold(c.to_lowercase().next().unwrap_or(c)))
        } else if let Some(d) = leet_digit(c) {
            Some(d)
        } else if c.is_alphanumeric() {
            Some(c)
        } else if let Some(s) = leet_symbol(c) {
            (inside || !edges_are_punctuation).then_some(s)
        } else {
            None
        };
        if let Some(c) = mapped {
            out.push(Ch { c, start, end });
        }
    }
    out
}

/// A whitespace-separated token with every non-alphanumeric character other than leet symbols removed.
fn squash(chars: &[(char, usize, usize)], edges_are_punctuation: bool) -> Vec<Ch> {
    // Separators other than leet symbols vanish; the rest folds as in `normalise`.
    let kept: Vec<(char, usize, usize)> = chars
        .iter()
        .copied()
        .filter(|(c, _, _)| c.is_alphanumeric() || leet_symbol(*c).is_some())
        .collect();
    normalise(&kept, edges_are_punctuation)
}

/// A match of `word` in `group`: the original byte span it covers.
fn find(group: &[Ch], word: &Word) -> Option<(usize, usize)> {
    let runs = runs_of(group);
    let n = word.runs.len();
    let fits = |r: &(char, usize, usize, usize), w: &(char, usize)| r.0 == w.0 && r.1 >= w.1;
    if word.whole {
        if runs.len() >= n && runs[..n].iter().zip(&word.runs).all(|(r, w)| fits(r, w)) {
            let tail: String = runs[n..]
                .iter()
                .flat_map(|r| std::iter::repeat_n(r.0, r.1))
                .collect();
            // A tail run that the word's last run continues (`asss`) is already counted in `fits`.
            if tail.is_empty() || SUFFIXES.contains(&tail.as_str()) {
                return Some((runs[0].2, runs.last()?.3));
            }
        }
        // `fuckkking`: the word's last letter repeated into its ending.
        None
    } else {
        for i in 0..runs.len() {
            if i + n <= runs.len()
                && runs[i..i + n].iter().zip(&word.runs).all(|(r, w)| fits(r, w))
            {
                return Some((runs[i].2, runs[i + n - 1].3));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filter() -> Filter {
        Filter::new(
            include_str!("default_censor.txt"),
            include_str!("default_block.txt"),
        )
    }
    fn clean(s: &str) -> String {
        filter().check(s).text
    }

    #[test]
    fn plain_words_are_masked() {
        assert_eq!(clean("what the fuck"), "what the ***");
        assert_eq!(clean("Fuck you"), "*** you");
        assert_eq!(clean("shit!"), "***!");
        assert_eq!(clean("you are an asshole, really"), "you are an ***, really");
    }
    #[test]
    fn endings_are_masked() {
        assert_eq!(clean("fucking idiot"), "*** idiot");
        assert_eq!(clean("those asses"), "those ***");
        assert_eq!(clean("shitheads"), "***");
    }
    #[test]
    fn punctuation_and_spacing_are_normalised() {
        assert_eq!(clean("f.u.c.k"), "***");
        assert_eq!(clean("f u c k you"), "*** you");
        assert_eq!(clean("f-u-c-k"), "***");
        assert_eq!(clean("fu.ck"), "***");
        assert_eq!(clean("what.fuck"), "what.***");
        assert_eq!(clean("f_u_c_k"), "***");
    }
    #[test]
    fn repeated_letters_are_normalised() {
        assert_eq!(clean("fuuuuck"), "***");
        assert_eq!(clean("shiiit"), "***");
        assert_eq!(clean("assss"), "***");
        assert_eq!(clean("FUUUCK"), "***");
    }
    #[test]
    fn leetspeak_is_normalised() {
        assert_eq!(clean("sh1t"), "***");
        assert_eq!(clean("fu(k"), "fu(k");
        assert_eq!(clean("a$$"), "***");
        assert_eq!(clean("sh!t"), "***");
        assert_eq!(clean("b1tch"), "***");
        assert_eq!(clean("fück"), "***");
        assert_eq!(clean("n1gg3r"), "***");
    }
    #[test]
    fn innocent_words_survive() {
        for s in [
            "class", "assassin", "Scunthorpe", "pass the grass", "classic bass", "cocktail", "Dickens",
            "analysis", "cumin", "as", "assume", "mass", "hello", "bitcoin", "raccoon", "Essex",
            "I like to pass", "title", "shiitake mushrooms", "peniston", "a b c", "Hancock", "cockpit",
            "assistant", "passport", "fire retardant",
        ] {
            let v = filter().check(s);
            assert_eq!(v.text, s, "{s}");
            assert!(!v.changed(), "{s}");
        }
    }
    #[test]
    fn short_words_inside_a_sentence_survive() {
        assert_eq!(clean("I am in class with the assassin"), "I am in class with the assassin");
        assert_eq!(clean("pass the ass"), "pass the ***");
    }
    #[test]
    fn block_list_reports_separately() {
        let v = filter().check("you n i g g e r");
        assert_eq!(v.blocked, ["nigger"]);
        assert_eq!(v.text, "you ***");
        let v = filter().check("raccoon coon");
        assert_eq!(v.blocked, ["coon"]);
        assert_eq!(v.text, "raccoon ***");
        assert!(filter().check("fire retardant").blocked.is_empty());
        assert!(!filter().check("retard").blocked.is_empty());
    }
    #[test]
    fn spans_keep_the_surrounding_text() {
        assert_eq!(clean("a fuck, b shit."), "a ***, b ***.");
        assert_eq!(clean("héllo wörld fuck"), "héllo wörld ***");
    }
}
