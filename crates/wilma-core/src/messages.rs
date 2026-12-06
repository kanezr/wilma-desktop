use ammonia::Builder;
use futures_util::StreamExt;
use scraper::{ElementRef, Html, Node, Selector};
use serde::{Deserialize, Serialize};

use crate::{client::WilmaClient, WilmaError};

const MAX_PRINTABLE_MESSAGE_BYTES: usize = 5 * 1024 * 1024;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrintableMessage {
    pub subject: String,
    pub sender: Option<String>,
    pub recipients: Vec<String>,
    pub sent_at: Option<String>,
    pub markdown: String,
    #[serde(default)]
    pub replies: Vec<PrintableMessageReply>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrintableMessageReply {
    pub subject: Option<String>,
    pub sender: Option<String>,
    pub sent_at: Option<String>,
    pub markdown: String,
}

pub(crate) async fn fetch_printable_message(
    client: &mut WilmaClient,
    message_id: u64,
    user_id: Option<&str>,
) -> Result<String, WilmaError> {
    let response = client
        .get_printable_message_response(message_id, user_id)
        .await?;
    if response
        .content_length()
        .is_some_and(|length| length > MAX_PRINTABLE_MESSAGE_BYTES as u64)
    {
        return Err(WilmaError::MessageTooLarge);
    }

    let mut stream = response.bytes_stream();
    let mut html = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(WilmaError::ResponseRead)?;
        if html.len().saturating_add(chunk.len()) > MAX_PRINTABLE_MESSAGE_BYTES {
            return Err(WilmaError::MessageTooLarge);
        }
        html.extend_from_slice(&chunk);
    }

    String::from_utf8(html).map_err(|_| WilmaError::InvalidMessageEncoding)
}

pub fn parse_printable_message(html: &str) -> Result<PrintableMessage, WilmaError> {
    if html.len() > MAX_PRINTABLE_MESSAGE_BYTES {
        return Err(WilmaError::MessageTooLarge);
    }

    let document = Html::parse_document(html);
    let body_selector = selector("body")?;
    let heading_selector = selector("h1")?;
    let table_selector = selector("table")?;
    let reply_box_selector = selector(".m-replybox")?;

    let body = document
        .select(&body_selector)
        .next()
        .ok_or(WilmaError::UnsupportedPrintableMessage)?;
    let subject = body
        .select(&heading_selector)
        .next()
        .map(element_text)
        .filter(|value| !value.is_empty())
        .ok_or(WilmaError::UnsupportedPrintableMessage)?;
    let metadata_table = body
        .select(&table_selector)
        .next()
        .ok_or(WilmaError::UnsupportedPrintableMessage)?;

    let (sender, recipients, sent_at) = parse_metadata(metadata_table)?;
    let mut replies = parse_heading_replies(body)?;
    for reply_box in body.select(&reply_box_selector) {
        replies.push(parse_reply_box(reply_box)?);
    }

    let body_html = message_body_html(body, metadata_table);
    let markdown = sanitized_markdown(&body_html)?;
    if markdown.is_empty() && replies.is_empty() {
        return Err(WilmaError::UnsupportedPrintableMessage);
    }
    let output_size = replies.iter().try_fold(markdown.len(), |total, reply| {
        total.checked_add(reply.markdown.len())
    });
    if output_size.map_or(true, |size| size > MAX_PRINTABLE_MESSAGE_BYTES) {
        return Err(WilmaError::MessageTooLarge);
    }

    Ok(PrintableMessage {
        subject,
        sender,
        recipients,
        sent_at,
        markdown,
        replies,
    })
}

fn parse_metadata(
    metadata_table: ElementRef<'_>,
) -> Result<(Option<String>, Vec<String>, Option<String>), WilmaError> {
    let mut sender = None;
    let mut recipients = Vec::new();
    let mut sent_at = None;
    let row_selector = selector("tr")?;
    let header_selector = selector("th")?;
    let cell_selector = selector("td")?;
    for row in metadata_table.select(&row_selector) {
        let Some(label) = row.select(&header_selector).next().map(element_text) else {
            continue;
        };
        let Some(value) = row.select(&cell_selector).next().map(element_text) else {
            continue;
        };
        let label = label.trim().trim_end_matches(':').to_lowercase();
        if matches!(label.as_str(), "lähettäjä" | "sender" | "from") {
            sender = nonempty(value);
        } else if matches!(
            label.as_str(),
            "vastaanottaja" | "vastaanottajat" | "recipient" | "recipients" | "to"
        ) {
            let value = value.trim();
            if !value.is_empty()
                && !value.eq_ignore_ascii_case("piilotettu")
                && !value.eq_ignore_ascii_case("hidden")
            {
                recipients.push(value.to_owned());
            }
        } else if matches!(label.as_str(), "lähetetty" | "sent" | "date") {
            sent_at = nonempty(value);
        }
    }
    Ok((sender, recipients, sent_at))
}

fn parse_heading_replies(body: ElementRef<'_>) -> Result<Vec<PrintableMessageReply>, WilmaError> {
    let children: Vec<_> = body.children().collect();
    let heading_indexes: Vec<_> = children
        .iter()
        .enumerate()
        .filter_map(|(index, child)| {
            ElementRef::wrap(*child)
                .filter(|element| element.value().name() == "h1")
                .map(|_| index)
        })
        .collect();
    let mut replies = Vec::new();

    for (heading_position, heading_index) in heading_indexes.iter().enumerate().skip(1) {
        let next_heading = heading_indexes
            .get(heading_position + 1)
            .copied()
            .unwrap_or(children.len());
        let heading = ElementRef::wrap(children[*heading_index])
            .ok_or(WilmaError::UnsupportedPrintableMessage)?;
        let metadata_table = children[*heading_index + 1..next_heading]
            .iter()
            .find_map(|child| {
                ElementRef::wrap(*child).filter(|element| element.value().name() == "table")
            })
            .ok_or(WilmaError::UnsupportedPrintableMessage)?;
        let metadata_index = children[*heading_index + 1..next_heading]
            .iter()
            .position(|child| {
                ElementRef::wrap(*child).is_some_and(|element| element.value().name() == "table")
            })
            .map(|offset| heading_index + 1 + offset)
            .ok_or(WilmaError::UnsupportedPrintableMessage)?;
        let html = sibling_content_html(body, metadata_index + 1, next_heading, true);
        let markdown = sanitized_markdown(&html)?;
        if markdown.is_empty() {
            return Err(WilmaError::UnsupportedPrintableMessage);
        }
        let (sender, _, sent_at) = parse_metadata(metadata_table)?;
        replies.push(PrintableMessageReply {
            subject: nonempty(element_text(heading)),
            sender,
            sent_at,
            markdown,
        });
    }

    Ok(replies)
}

fn parse_reply_box(reply_box: ElementRef<'_>) -> Result<PrintableMessageReply, WilmaError> {
    let heading_selector = selector("h2")?;
    let inner_selector = selector(".inner")?;
    let heading = reply_box
        .select(&heading_selector)
        .next()
        .map(element_text)
        .filter(|value| !value.is_empty())
        .ok_or(WilmaError::UnsupportedPrintableMessage)?;
    let inner = reply_box
        .select(&inner_selector)
        .next()
        .ok_or(WilmaError::UnsupportedPrintableMessage)?;
    let (sender, sent_at) = split_reply_heading(&heading);
    let markdown = sanitized_markdown(&inner.html())?;
    if markdown.is_empty() {
        return Err(WilmaError::UnsupportedPrintableMessage);
    }

    Ok(PrintableMessageReply {
        subject: None,
        sender,
        sent_at,
        markdown,
    })
}

fn split_reply_heading(heading: &str) -> (Option<String>, Option<String>) {
    for separator in [" vastasi ", " replied "] {
        if let Some(index) = heading
            .as_bytes()
            .windows(separator.len())
            .position(|window| window.eq_ignore_ascii_case(separator.as_bytes()))
        {
            let sender = nonempty(heading[..index].to_owned());
            let sent_at = nonempty(heading[index + separator.len()..].to_owned());
            if sender.is_some() && sent_at.is_some() {
                return (sender, sent_at);
            }
        }
    }
    (nonempty(heading.to_owned()), None)
}

pub(crate) fn sanitized_markdown(html: &str) -> Result<String, WilmaError> {
    let safe_html = Builder::default().clean(html).to_string();
    htmd::convert(&safe_html)
        .map(|markdown| markdown.trim().to_owned())
        .map_err(|_| WilmaError::HtmlParser)
}

fn message_body_html(body: ElementRef<'_>, metadata_table: ElementRef<'_>) -> String {
    let metadata_index = body
        .children()
        .position(|child| child == *metadata_table)
        .unwrap_or(0);
    sibling_content_html(body, metadata_index + 1, usize::MAX, true)
}

fn sibling_content_html(
    body: ElementRef<'_>,
    start: usize,
    end: usize,
    stop_on_heading: bool,
) -> String {
    let mut html = String::new();
    for child in body.children().take(end).skip(start) {
        match child.value() {
            Node::Element(_) => {
                let Some(element) = ElementRef::wrap(child) else {
                    continue;
                };
                let class_names = element.attr("class").unwrap_or_default().split_whitespace();
                let is_reply_box = class_names.into_iter().any(|name| name == "m-replybox");
                let is_footer = element
                    .attr("class")
                    .unwrap_or_default()
                    .split_whitespace()
                    .any(|name| name == "printout-footer");
                if is_footer || is_reply_box || stop_on_heading && element.value().name() == "h1" {
                    break;
                }
                if matches!(element.value().name(), "script" | "style" | "link" | "meta") {
                    continue;
                }
                html.push_str(&element.html());
            }
            Node::Text(text) => html.push_str(&escape_text(&text.text)),
            _ => {}
        }
    }
    html
}

fn element_text(element: ElementRef<'_>) -> String {
    element
        .text()
        .collect::<String>()
        .replace('\u{a0}', " ")
        .trim()
        .to_owned()
}

fn nonempty(value: String) -> Option<String> {
    let value = value.trim().to_owned();
    (!value.is_empty()).then_some(value)
}

fn selector(value: &str) -> Result<Selector, WilmaError> {
    Selector::parse(value).map_err(|_| WilmaError::HtmlParser)
}

fn escape_text(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::{parse_printable_message, PrintableMessage};
    use crate::WilmaError;

    const SAMPLE: &str = r#"
        <!doctype html>
        <html lang="fi"><head><title>Subject</title>
        <link rel="stylesheet" href="https://example.test/printable.css">
        </head><body>
        <h1>Subject</h1>
        <table>
          <tr><th>Vastaanottajat:</th><td>Hidden</td></tr>
          <tr><th>Lähettäjä:</th><td>Teacher</td></tr>
          <tr><th>Lähetetty:</th><td>3.12.2026 klo 17:25</td></tr>
        </table>
        <p>Hello <strong>students</strong>.</p>
        <p>A second paragraph with <a href="https://example.test/info">a link</a>.</p>
        <div class="printout-footer"><p>Printed by Wilma</p></div>
        <script>alert('no');</script></body></html>
    "#;

    #[test]
    fn extracts_printable_message_metadata_and_converts_body() {
        let parsed = parse_printable_message(SAMPLE).unwrap();
        assert_eq!(parsed.subject, "Subject");
        assert_eq!(parsed.sender.as_deref(), Some("Teacher"));
        assert!(parsed.recipients.is_empty());
        assert_eq!(parsed.sent_at.as_deref(), Some("3.12.2026 klo 17:25"));
        assert!(parsed.markdown.contains("Hello **students**."));
        assert!(parsed
            .markdown
            .contains("[a link](https://example.test/info)"));
        assert!(!parsed.markdown.contains("Printed by Wilma"));
    }

    #[test]
    fn extracts_and_sanitizes_reply_boxes() {
        let html = r#"
            <html><body>
              <h1>Subject</h1>
              <table>
                <tr><th>Sender:</th><td>Student</td></tr>
                <tr><th>Sent:</th><td>Today</td></tr>
              </table>
              <p>Original message.</p>
              <div class="m-replybox">
                <h2>Teacher replied 4.12.2026 10:08</h2>
                <div class="inner">
                  <p>Reply <strong>content</strong>.</p>
                  <script>steal()</script>
                  <p onclick="steal()">Safe reply text</p>
                </div>
              </div>
              <div class="printout-footer">Printed</div>
            </body></html>
        "#;
        let parsed = parse_printable_message(html).unwrap();
        assert_eq!(parsed.markdown, "Original message.");
        assert_eq!(parsed.replies.len(), 1);
        assert_eq!(parsed.replies[0].sender.as_deref(), Some("Teacher"));
        assert_eq!(
            parsed.replies[0].sent_at.as_deref(),
            Some("4.12.2026 10:08")
        );
        assert!(parsed.replies[0].markdown.contains("Reply **content**."));
        assert!(parsed.replies[0].markdown.contains("Safe reply text"));
        assert!(!parsed.replies[0].markdown.contains("steal()"));
    }

    #[test]
    fn extracts_quoted_messages_as_thread_replies() {
        let html = r#"
            <html><body>
              <h1>Re: Subject</h1>
              <table>
                <tr><th>Sender:</th><td>Teacher</td></tr>
                <tr><th>Sent:</th><td>Today</td></tr>
              </table>
              <p>Latest message.</p>
              <h1>Subject</h1>
              <table>
                <tr><th>Sender:</th><td>Student</td></tr>
                <tr><th>Sent:</th><td>Yesterday</td></tr>
              </table>
              <p>Earlier message.</p>
              <div class="printout-footer">Printed</div>
            </body></html>
        "#;
        let parsed = parse_printable_message(html).unwrap();
        assert_eq!(parsed.markdown, "Latest message.");
        assert_eq!(parsed.replies.len(), 1);
        assert_eq!(parsed.replies[0].subject.as_deref(), Some("Subject"));
        assert_eq!(parsed.replies[0].sender.as_deref(), Some("Student"));
        assert_eq!(parsed.replies[0].sent_at.as_deref(), Some("Yesterday"));
        assert_eq!(parsed.replies[0].markdown, "Earlier message.");
    }

    #[test]
    fn older_cached_messages_without_replies_still_deserialize() {
        let cached = r#"{
            "subject":"Subject",
            "sender":null,
            "recipients":[],
            "sentAt":null,
            "markdown":"Cached message"
        }"#;
        let parsed: PrintableMessage = serde_json::from_str(cached).unwrap();
        assert!(parsed.replies.is_empty());
    }

    #[test]
    fn sanitizes_active_content_before_markdown_conversion() {
        let html = r#"
            <h1>Subject</h1><table>
              <tr><th>Sender:</th><td>Teacher</td></tr>
            </table>
            <p onclick="steal()">Safe text</p>
            <script>steal()</script>
            <a href="javascript:steal()">unsafe link</a>
            <img src="https://tracker.example/pixel.png" onerror="steal()" alt="pixel">
        "#;
        let parsed = parse_printable_message(html).unwrap();
        assert!(!parsed.markdown.contains("steal()"));
        assert!(!parsed.markdown.contains("javascript:"));
        assert!(parsed.markdown.contains("Safe text"));
        assert!(parsed
            .markdown
            .contains("https://tracker.example/pixel.png"));
    }

    #[test]
    fn rejects_an_unknown_printable_page_structure() {
        assert!(matches!(
            parse_printable_message("<html><body><p>Unknown</p></body></html>"),
            Err(WilmaError::UnsupportedPrintableMessage)
        ));
    }

    #[test]
    fn recovers_wilmas_implicit_table_rows() {
        let html = r#"
            <html><body><h1>Subject</h1><table>
              <th>Recipients:</th><td><i>Hidden</i><br></td></tr>
              <tr><tr><th>From:</th><td>Teacher</td></tr>
              <tr><th>Sent:</th><td>Today</td></tr>
            </table><p>Body text</p></body></html>
        "#;
        let parsed = parse_printable_message(html).unwrap();
        assert_eq!(parsed.sender.as_deref(), Some("Teacher"));
        assert_eq!(parsed.sent_at.as_deref(), Some("Today"));
        assert!(parsed.markdown.contains("Body text"));
    }
}
