use std::collections::HashMap;

use chrono::{Datelike, NaiveDate};
use scraper::{ElementRef, Html, Selector};
use serde::Serialize;

use crate::{messages::sanitized_markdown, WilmaError};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum BulletinSection {
    Current,
    Permanent,
    Old,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Bulletin {
    pub id: u64,
    pub title: String,
    pub section: Option<BulletinSection>,
    pub date: Option<NaiveDate>,
    pub author: Option<String>,
    pub audience: Option<String>,
    pub content: Option<String>,
}

pub(crate) fn parse_bulletin_list(
    html: &str,
    today: NaiveDate,
) -> Result<Vec<Bulletin>, WilmaError> {
    let main_selector = selector("main")?;
    let panel_selector = selector(".panel")?;
    let heading_selector = selector("h2")?;
    let link_selector = selector("a[href]")?;
    let title_selector = selector("h3, h4")?;
    let author_selector = selector("a.profile-link, span.tooltip")?;
    let document = Html::parse_document(html);
    let root = document
        .select(&main_selector)
        .next()
        .unwrap_or_else(|| document.root_element());
    let mut found = HashMap::<u64, Bulletin>::new();

    for panel in root.select(&panel_selector) {
        let headings: Vec<_> = panel
            .select(&heading_selector)
            .filter_map(|heading| {
                let date = parse_short_date(&element_text(heading), today)?;
                Some((heading, date))
            })
            .collect();
        let bulletins = if headings.is_empty() {
            let section = if panel
                .value()
                .classes()
                .any(|class| class.starts_with("hidden-"))
            {
                BulletinSection::Old
            } else {
                BulletinSection::Permanent
            };
            parse_link_panel(panel, section, &link_selector)
        } else {
            parse_current_panel(
                panel,
                &headings,
                &link_selector,
                &title_selector,
                &author_selector,
            )
        };

        for bulletin in bulletins {
            let replace = found
                .get(&bulletin.id)
                .map(|existing| section_rank(bulletin.section) < section_rank(existing.section))
                .unwrap_or(true);
            if replace {
                found.insert(bulletin.id, bulletin);
            }
        }
    }

    let mut bulletins: Vec<_> = found.into_values().collect();
    bulletins.sort_by_key(|bulletin| {
        (
            section_rank(bulletin.section),
            std::cmp::Reverse(bulletin.date),
            std::cmp::Reverse(bulletin.id),
        )
    });
    Ok(bulletins)
}

pub(crate) fn parse_bulletin(
    html: &str,
    news_id: u64,
    today: NaiveDate,
) -> Result<Bulletin, WilmaError> {
    let main_selector = selector("main")?;
    let panel_body_selector = selector(".panel-body")?;
    let body_selector = selector("body")?;
    let content_selector = selector("#news-content")?;
    let heading_selector = selector("h1, h2, h3")?;
    let primary_heading_selector = selector("h1")?;
    let printable_content_selector = selector("p, li")?;
    let footer_selector = selector(".horizontal-link-container")?;
    let span_selector = selector("span")?;
    let hr_selector = selector("hr")?;
    let document = Html::parse_document(html);
    let main = document
        .select(&main_selector)
        .next()
        .unwrap_or_else(|| document.root_element());
    let printable_body = document.select(&body_selector).next().unwrap_or(main);
    let content_element = main.select(&content_selector).next();
    let body = content_element
        .and_then(|content| {
            content
                .ancestors()
                .filter_map(ElementRef::wrap)
                .find(|element| has_class(*element, "panel-body"))
        })
        .or_else(|| main.select(&panel_body_selector).next())
        .unwrap_or(printable_body);

    let title = body
        .select(&heading_selector)
        .next()
        .map(element_text)
        .unwrap_or_default();

    let mut content_html_parts = Vec::new();
    if let Some(content) = content_element {
        let mut leading_parts = Vec::new();
        for sibling in content.prev_siblings() {
            if let Some(element) = ElementRef::wrap(sibling) {
                if matches!(element.value().name(), "h1" | "h2" | "h3") {
                    break;
                }
                if !element_text(element).is_empty() {
                    leading_parts.push(element.html());
                }
            }
        }
        leading_parts.reverse();
        content_html_parts.extend(leading_parts);
        content_html_parts.push(content.html());
    }
    if content_element.is_none() && body.select(&primary_heading_selector).next().is_some() {
        content_html_parts = body
            .select(&printable_content_selector)
            .filter(|element| {
                !element
                    .ancestors()
                    .filter_map(ElementRef::wrap)
                    .any(|ancestor| {
                        has_class(ancestor, "printout-footer")
                            || has_class(ancestor, "horizontal-link-container")
                    })
            })
            .filter(|element| !element_text(*element).is_empty())
            .map(|element| element.html())
            .collect();
    }
    let content = if content_html_parts.is_empty() {
        None
    } else {
        let html = content_html_parts.join("\n");
        let markdown = sanitized_markdown(&html)?;
        (!markdown.is_empty()).then_some(markdown)
    };

    if title.is_empty() && content.is_none() {
        return Ok(Bulletin {
            id: news_id,
            title,
            section: None,
            date: None,
            author: None,
            audience: None,
            content,
        });
    }
    if content.is_none() {
        return Err(WilmaError::UnsupportedPrintableBulletin);
    }

    let footer = body.select(&footer_selector).next();
    let mut published = None;
    let mut author = None;
    if let Some(footer) = footer {
        for span in footer.select(&span_selector) {
            let text = element_text(span);
            if published.is_none() {
                published = parse_date_in_text(&text, today);
            }
            if author.is_none()
                && !text.is_empty()
                && !span
                    .value()
                    .classes()
                    .any(|class| class.starts_with("vismaicon"))
            {
                author = span
                    .value()
                    .attr("title")
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned)
                    .or_else(|| Some(text));
            }
        }
    }

    let audience = body
        .select(&hr_selector)
        .next()
        .and_then(|separator| {
            separator
                .next_siblings()
                .filter_map(ElementRef::wrap)
                .find(|element| {
                    element.value().name() == "div"
                        && !has_class(*element, "horizontal-link-container")
                })
        })
        .map(element_text)
        .filter(|text| !text.is_empty());

    Ok(Bulletin {
        id: news_id,
        title,
        section: None,
        date: published,
        author,
        audience,
        content,
    })
}

fn parse_link_panel(
    panel: ElementRef<'_>,
    section: BulletinSection,
    link_selector: &Selector,
) -> Vec<Bulletin> {
    panel
        .select(link_selector)
        .filter_map(|link| {
            let id = bulletin_id(link.value().attr("href")?)?;
            let title = element_text(link);
            (!title.is_empty()).then_some(Bulletin {
                id,
                title,
                section: Some(section),
                date: None,
                author: None,
                audience: None,
                content: None,
            })
        })
        .collect()
}

fn parse_current_panel(
    panel: ElementRef<'_>,
    headings: &[(ElementRef<'_>, NaiveDate)],
    link_selector: &Selector,
    title_selector: &Selector,
    author_selector: &Selector,
) -> Vec<Bulletin> {
    let mut bulletins = Vec::new();
    for (heading, date) in headings {
        for sibling in heading.next_siblings() {
            let Some(item) = ElementRef::wrap(sibling) else {
                continue;
            };
            if item.value().name() == "h2" {
                break;
            }
            if !item
                .ancestors()
                .filter_map(ElementRef::wrap)
                .any(|ancestor| ancestor.id() == panel.id())
            {
                break;
            }
            let Some(id) = item
                .select(link_selector)
                .filter_map(|link| link.value().attr("href").and_then(bulletin_id))
                .next()
            else {
                continue;
            };
            let title = item
                .select(title_selector)
                .next()
                .map(element_text)
                .unwrap_or_default();
            let author = item.select(author_selector).find_map(|candidate| {
                candidate
                    .value()
                    .attr("title")
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned)
                    .or_else(|| {
                        let text = element_text(candidate);
                        (!text.is_empty()).then_some(text)
                    })
            });
            bulletins.push(Bulletin {
                id,
                title,
                section: Some(BulletinSection::Current),
                date: Some(*date),
                author,
                audience: None,
                content: None,
            });
        }
    }
    bulletins
}

fn bulletin_id(href: &str) -> Option<u64> {
    let after_news = href.split_once("/news/")?.1;
    let digits = after_news
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>();
    let remaining = &after_news[digits.len()..];
    if digits.is_empty()
        || (!remaining.is_empty() && !remaining.starts_with('?') && !remaining.starts_with('#'))
    {
        return None;
    }
    digits.parse().ok()
}

fn parse_short_date(value: &str, today: NaiveDate) -> Option<NaiveDate> {
    let value = value.trim().trim_end_matches('.');
    let parts: Vec<_> = value.split('.').collect();
    if !(parts.len() == 2 || parts.len() == 3) {
        return None;
    }
    let day = parts[0].parse::<u32>().ok()?;
    let month = parts[1].parse::<u32>().ok()?;
    let year = if parts.len() == 3 {
        parts[2].parse::<i32>().ok()?
    } else {
        today.year()
    };
    let date = NaiveDate::from_ymd_opt(year, month, day)?;
    if parts.len() == 2 && date > today {
        NaiveDate::from_ymd_opt(year.checked_sub(1)?, month, day)
    } else {
        Some(date)
    }
}

fn parse_date_in_text(text: &str, today: NaiveDate) -> Option<NaiveDate> {
    text.split_whitespace()
        .filter_map(|part| {
            let candidate = part
                .trim_matches(|character: char| !character.is_ascii_digit() && character != '.');
            parse_short_date(candidate, today)
        })
        .next()
}

fn section_rank(section: Option<BulletinSection>) -> u8 {
    match section {
        Some(BulletinSection::Current) => 0,
        Some(BulletinSection::Permanent) => 1,
        Some(BulletinSection::Old) | None => 2,
    }
}

fn has_class(element: ElementRef<'_>, expected: &str) -> bool {
    element.value().classes().any(|class| class == expected)
}

fn element_text(element: ElementRef<'_>) -> String {
    element
        .text()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn selector(value: &str) -> Result<Selector, WilmaError> {
    Selector::parse(value).map_err(|_| WilmaError::HtmlParser)
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::{bulletin_id, parse_bulletin, parse_bulletin_list, BulletinSection};

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 11, 1).expect("valid date")
    }

    #[test]
    fn parses_sections_deduplicates_and_orders_bulletins() {
        let html = include_str!("../tests/fixtures/bulletins_list.html");
        let bulletins = parse_bulletin_list(html, today()).expect("bulletin list parses");

        assert_eq!(
            bulletins
                .iter()
                .map(|bulletin| (bulletin.id, bulletin.section))
                .collect::<Vec<_>>(),
            vec![
                (300, Some(BulletinSection::Current)),
                (200, Some(BulletinSection::Current)),
                (100, Some(BulletinSection::Permanent)),
                (50, Some(BulletinSection::Old)),
            ]
        );
        assert_eq!(bulletins[0].title, "Autumn concert");
        assert_eq!(bulletins[0].date, NaiveDate::from_ymd_opt(2026, 10, 19));
        assert_eq!(bulletins[0].author.as_deref(), Some("Example teacher"));
        assert_eq!(bulletins[1].date, NaiveDate::from_ymd_opt(2025, 12, 24));
        assert!(bulletins[2].date.is_none());
    }

    #[test]
    fn preserves_bulletin_detail_formatting_as_sanitized_markdown() {
        let bulletin = parse_bulletin(
            include_str!("../tests/fixtures/bulletin_detail.html"),
            300,
            today(),
        )
        .expect("bulletin parses");

        assert_eq!(bulletin.title, "Autumn concert");
        assert_eq!(bulletin.date, NaiveDate::from_ymd_opt(2026, 10, 19));
        assert_eq!(bulletin.author.as_deref(), Some("Example teacher"));
        assert_eq!(bulletin.audience.as_deref(), Some("Students and guardians"));
        let content = bulletin.content.as_deref().expect("bulletin content");
        assert!(content.contains("**Lead paragraph**"));
        assert!(content.contains("*concert*"));
        assert!(!bulletin
            .content
            .as_deref()
            .unwrap_or_default()
            .contains("<"));
    }

    #[test]
    fn parses_standalone_printable_announcements_without_the_print_footer() {
        let bulletin = parse_bulletin(
            include_str!("../tests/fixtures/bulletin_printable.html"),
            301,
            today(),
        )
        .expect("printable bulletin parses");

        assert_eq!(bulletin.title, "Example notice");
        let content = bulletin.content.as_deref().expect("bulletin content");
        assert!(content.contains("**emphasis**"));
        assert!(content.contains("*highlighted text*"));
        assert!(!content.contains("Printed"));
        assert!(!content.contains("must not be included"));
    }

    #[test]
    fn sanitizes_printable_announcement_content_before_markdown_conversion() {
        let html = r#"
            <html><body>
              <h1>Notice</h1>
              <p onclick="steal()">Safe <strong>text</strong></p>
              <p><a href="javascript:steal()">unsafe link</a></p>
              <script>steal()</script>
              <div class="printout-footer">Printed by Wilma</div>
            </body></html>
        "#;
        let bulletin = parse_bulletin(html, 302, today()).expect("bulletin parses");
        let content = bulletin.content.as_deref().expect("bulletin content");

        assert!(content.contains("Safe **text**"));
        assert!(content.contains("unsafe link"));
        assert!(!content.contains("steal"));
        assert!(!content.contains("javascript:"));
        assert!(!content.contains("Printed by Wilma"));
    }

    #[test]
    fn tolerates_empty_or_unrecognized_bulletin_pages() {
        assert!(parse_bulletin_list("<html><main></main></html>", today())
            .expect("empty page parses")
            .is_empty());
        let bulletin = parse_bulletin("<html><main></main></html>", 9, today())
            .expect("sparse detail page parses");
        assert_eq!(bulletin.id, 9);
        assert!(bulletin.content.is_none());
        assert!(matches!(
            parse_bulletin(
                "<html><body><h1>Notice</h1><div>Unrecognized body</div></body></html>",
                10,
                today()
            ),
            Err(crate::WilmaError::UnsupportedPrintableBulletin)
        ));
    }

    #[test]
    fn accepts_only_complete_bulletin_id_links() {
        assert_eq!(bulletin_id("/!12345/news/300"), Some(300));
        assert_eq!(bulletin_id("/!12345/news/300?source=board"), Some(300));
        assert_eq!(bulletin_id("/!12345/news/300abc"), None);
        assert_eq!(bulletin_id("/!12345/news/300/extra"), None);
    }
}
