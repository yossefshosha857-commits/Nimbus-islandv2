// Tells in a few rows what someone has missed: which program it came from, and from
// whom. Nothing of it is written to the disk or sent anywhere.

use crate::orders;
use crate::settings::Language;
use crate::system::Notice;

/// What does not fit into so many rows is only counted.
const ROWS: usize = 4;
/// People in one row.
const NAMES: usize = 3;

/// The program that something came from, and what it says. A browser speaks for
/// websites and writes their address at the end.
fn source(n: &Notice) -> (&str, &str) {
    let (text, end) = n.body.rsplit_once(" · ").unwrap_or(("", &n.body));
    match orders::site_at(end) {
        Some(site) => (site, text),
        None => (&n.app, &n.body),
    }
}

/// The newest come first, like in the list.
pub fn rows(notices: &[&Notice], l: Language) -> Vec<String> {
    let mut groups: Vec<(&str, Vec<&Notice>)> = Vec::new();
    for n in notices {
        let (app, _) = source(n);
        match groups.iter_mut().find(|(name, _)| *name == app) {
            Some((_, list)) => list.push(n),
            None => groups.push((app, vec![n])),
        }
    }
    let fit = if groups.len() > ROWS { ROWS - 1 } else { ROWS };
    let mut rows: Vec<String> = groups.iter().take(fit).map(|(app, list)| row(app, list, l)).collect();
    let more: usize = groups.iter().skip(fit).map(|(_, list)| list.len()).sum();
    if more > 0 {
        rows.push(match l {
            Language::English => format!("and {more} more"),
            Language::Arabic => format!("و{more} غيرها"),
        });
    }
    rows
}

fn row(app: &str, list: &[&Notice], l: Language) -> String {
    if let [one] = list {
        let (_, text) = source(one);
        let whole = [if app == one.title { "" } else { app }, &one.title].map(str::trim);
        let whole = whole.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
        return if text.is_empty() { whole } else { format!("{whole}: {text}") };
    }
    let mut names: Vec<&str> = Vec::new();
    for n in list {
        if n.title != app && !n.title.is_empty() && !names.contains(&n.title.as_str()) {
            names.push(&n.title);
        }
    }
    names.truncate(NAMES);
    let count = list.len();
    let names = names.join(l.t(", ", "، "));
    if names.is_empty() { format!("{app} ({count})") } else { format!("{app} ({count}) · {names}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notice(app: &str, title: &str, body: &str) -> Notice {
        Notice { app: app.into(), title: title.into(), body: body.into(), ..Notice::default() }
    }

    fn told(list: &[Notice], l: Language) -> Vec<String> {
        rows(&list.iter().collect::<Vec<_>>(), l)
    }

    #[test]
    fn who_has_written_and_where() {
        let list = [
            notice("Brave", "Ahmed", "Are you coming? · web.whatsapp.com"),
            notice("Brave", "Noon", "Your order is on its way · mail.google.com"),
            notice("Gmail", "GitHub", "A new sign-in"),
            notice("Brave", "Noon", "A receipt · mail.google.com"),
            notice("Steam", "Steam", "The download is complete"),
        ];
        let want = ["WhatsApp · Ahmed: Are you coming?", "Gmail (3) · Noon, GitHub", "Steam: The download is complete"];
        assert_eq!(told(&list, Language::English), want);
        assert_eq!(told(&list, Language::Arabic)[1], "Gmail (3) · Noon، GitHub");
        assert_eq!(told(&[notice("", "Reminder", "")], Language::Arabic), ["Reminder"]);
        assert!(told(&[], Language::Arabic).is_empty());
    }

    #[test]
    fn many_programs_are_counted() {
        let four: Vec<Notice> = (0..4).map(|i| notice(&format!("App {i}"), "News", "")).collect();
        assert_eq!(told(&four, Language::English).len(), 4);
        let six: Vec<Notice> = (0..7).map(|i| notice(&format!("App {}", i % 6), "News", "")).collect();
        assert_eq!(told(&six, Language::English)[2..], ["App 2 · News", "and 3 more"]);
        assert_eq!(told(&six, Language::Arabic)[3], "و3 غيرها");
    }
}
