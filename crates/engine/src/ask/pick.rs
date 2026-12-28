//! A document longer than the model reads at once: the pages most about the question go, as many
//! as fit, in their own order. Scored like a search engine does: a word of the question counts
//! more on a page the rarer it is in the document.

use std::collections::{HashMap, HashSet};

fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() >= 3).map(str::to_lowercase).collect()
}

/// The pages (0-based, in page order) to send for `question` within `budget` characters of text.
/// `None` when every page fits.
pub(crate) fn pages_for(question: &str, pages: &[String], budget: usize) -> Option<Vec<usize>> {
    let total: usize = pages.iter().map(|p| p.chars().count()).sum();
    if total <= budget {
        return None;
    }
    let terms: HashSet<String> = words(question).into_iter().collect();
    let page_words: Vec<HashMap<String, usize>> = pages
        .iter()
        .map(|p| {
            let mut m = HashMap::new();
            for w in words(p) {
                *m.entry(w).or_insert(0) += 1;
            }
            m
        })
        .collect();
    let n = pages.len() as f64;
    let score = |m: &HashMap<String, usize>| -> f64 {
        terms
            .iter()
            .map(|t| {
                let tf = *m.get(t).unwrap_or(&0) as f64;
                let df = page_words.iter().filter(|p| p.contains_key(t)).count() as f64;
                if tf == 0.0 { 0.0 } else { (1.0 + tf.ln()) * ((n + 1.0) / (df + 0.5)).ln() }
            })
            .sum()
    };
    let mut order: Vec<(usize, f64)> = page_words.iter().enumerate().map(|(i, m)| (i, score(m))).collect();
    // Best first; without any match, the opening pages (they say what the document is).
    order.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut chosen = Vec::new();
    let mut used = 0;
    for (i, _) in order {
        let len = pages[i].chars().count();
        if used + len > budget {
            continue;
        }
        used += len;
        chosen.push(i);
    }
    chosen.sort_unstable();
    Some(chosen)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pages_about_the_question_are_sent_when_not_all_fit() {
        let filler = "lorem ipsum dolor sit amet ".repeat(40);
        let mut pages: Vec<String> = (0..20).map(|_| filler.clone()).collect();
        pages[13] = format!("{filler} The convergence proof uses a Lyapunov function.");
        pages[4] = format!("{filler} Convergence is discussed later.");
        let chosen = pages_for("How is convergence proved with the Lyapunov function?", &pages, filler.len() * 3).expect("some pages");
        assert!(chosen.contains(&13) && chosen.contains(&4), "{chosen:?}");
        assert!(chosen.len() <= 3 && chosen.windows(2).all(|w| w[0] < w[1]));
        assert!(pages_for("anything", &pages, usize::MAX).is_none(), "everything fits: everything goes");
    }
}
