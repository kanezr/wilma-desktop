use std::collections::HashMap;

use chrono::{Datelike, NaiveDate};
use regex::Regex;
use scraper::{ElementRef, Html, Selector};
use serde::Serialize;

use crate::WilmaError;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AttendanceRange {
    FourWeeks,
    Autumn,
    Spring,
    Period(i32),
    Custom {
        start: NaiveDate,
        end: NaiveDate,
    },
    #[default]
    SchoolYear,
}

impl AttendanceRange {
    pub(crate) fn query_params(self) -> Result<Vec<(&'static str, String)>, WilmaError> {
        let range = match self {
            Self::FourWeeks => 0,
            Self::Autumn => -1,
            Self::Spring => -2,
            Self::SchoolYear => -4,
            Self::Period(-3) => return Err(WilmaError::InvalidAttendanceRange),
            Self::Period(period) => period,
            Self::Custom { start, end } => {
                if start > end {
                    return Err(WilmaError::InvalidAttendanceRange);
                }
                return Ok(vec![
                    ("range", "-3".to_owned()),
                    ("first", format_finnish_date(start)),
                    ("last", format_finnish_date(end)),
                ]);
            }
        };
        Ok(vec![("range", range.to_string())])
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AttendanceMarkType {
    pub id: u64,
    pub code: String,
    pub description: String,
    pub color: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AttendanceMark {
    pub date: NaiveDate,
    pub mark_type: AttendanceMarkType,
    pub title: String,
    pub name: Option<String>,
    pub hour: Option<u32>,
    pub course: Option<String>,
    pub comment: Option<String>,
    pub teacher: Option<String>,
    pub teacher_code: Option<String>,
    pub clarification: Option<String>,
    pub key: String,
}

impl AttendanceMark {
    fn identity(&self) -> String {
        [
            self.date.format("%Y-%m-%d").to_string(),
            self.hour.map_or_else(String::new, |hour| hour.to_string()),
            self.mark_type.id.to_string(),
            self.course.clone().unwrap_or_default(),
            self.teacher_code.clone().unwrap_or_default(),
            self.name.clone().unwrap_or_default(),
        ]
        .join("|")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct AttendanceReport {
    pub marks: Vec<AttendanceMark>,
    pub types: Vec<AttendanceMarkType>,
}

impl AttendanceReport {
    pub fn latest(&self) -> Option<&AttendanceMark> {
        self.marks
            .iter()
            .max_by_key(|mark| (mark.date, mark.hour.unwrap_or_default()))
    }

    pub fn marks_of_type(&self, type_ids: &[u64]) -> Vec<&AttendanceMark> {
        self.marks
            .iter()
            .filter(|mark| type_ids.contains(&mark.mark_type.id))
            .collect()
    }

    pub fn marks_with_code(&self, code: &str) -> Vec<&AttendanceMark> {
        self.marks
            .iter()
            .filter(|mark| mark.mark_type.code == code)
            .collect()
    }
}

pub(crate) fn parse_attendance_html(html: &str) -> Result<AttendanceReport, WilmaError> {
    let document = Html::parse_document(html);
    let type_regex = Regex::new(r"^at-tp(\d+)$").map_err(|_| WilmaError::HtmlParser)?;
    let color_regex =
        Regex::new(r"(?is)[^{}]*\.at-tp(\d+)[^{}]*\{[^}]*?background-color\s*:\s*(#[0-9a-f]{3,8})")
            .map_err(|_| WilmaError::HtmlParser)?;
    let teacher_suffix_regex = Regex::new(
        r"(?s)^(?P<body>.*?) /(?P<teacher>[^/]+?)(?: - (?P<clarification>\d{1,2}\.\d{1,2}\.(?:\d{4})? /.+))?$",
    )
    .map_err(|_| WilmaError::HtmlParser)?;
    let course_code_regex = Regex::new(r"^\S+\d$").map_err(|_| WilmaError::HtmlParser)?;
    let legend_selector = Selector::parse(".legend").map_err(|_| WilmaError::HtmlParser)?;
    let table_selector = Selector::parse("table").map_err(|_| WilmaError::HtmlParser)?;
    let row_selector = Selector::parse("tr").map_err(|_| WilmaError::HtmlParser)?;
    let table_cell_selector = Selector::parse("td, th").map_err(|_| WilmaError::HtmlParser)?;
    let attendance_cell_selector =
        Selector::parse("td.event").map_err(|_| WilmaError::HtmlParser)?;
    let header_row_selector = Selector::parse("thead tr").map_err(|_| WilmaError::HtmlParser)?;
    let body_selector = Selector::parse("tbody").map_err(|_| WilmaError::HtmlParser)?;
    let sup_selector = Selector::parse("sup").map_err(|_| WilmaError::HtmlParser)?;
    let mut colors = HashMap::new();
    for captures in color_regex.captures_iter(html) {
        if let (Some(id), Some(color)) = (captures.get(1), captures.get(2)) {
            if let Ok(id) = id.as_str().parse::<u64>() {
                colors.insert(id, color.as_str().to_ascii_uppercase());
            }
        }
    }

    let mut report = AttendanceReport::default();
    for legend in document.select(&legend_selector) {
        for row in legend.select(&row_selector) {
            let cells: Vec<_> = row.select(&table_cell_selector).collect();
            if cells.len() < 2 {
                continue;
            }
            let Some(id) = type_id(cells[0], &type_regex) else {
                continue;
            };
            report.types.push(AttendanceMarkType {
                id,
                code: element_text(cells[0]),
                description: element_text(cells[1]),
                color: colors.get(&id).cloned(),
            });
        }
    }

    let types_by_id: HashMap<_, _> = report
        .types
        .iter()
        .cloned()
        .map(|mark_type| (mark_type.id, mark_type))
        .collect();
    let tables: Vec<_> = document.select(&table_selector).collect();
    let attendance_tables: Vec<_> = tables
        .iter()
        .copied()
        .filter(|table| {
            table
                .value()
                .classes()
                .any(|class| class.starts_with("attendance"))
        })
        .collect();
    let tables = if attendance_tables.is_empty() {
        tables
            .into_iter()
            .filter(|table| {
                table.select(&attendance_cell_selector).next().is_some()
                    && !is_inside_legend(*table)
            })
            .collect()
    } else {
        attendance_tables
    };

    for table in tables {
        let hours = table
            .select(&header_row_selector)
            .next()
            .map(|header| hour_columns(header, &table_cell_selector))
            .unwrap_or_default();
        let body = table.select(&body_selector).next().unwrap_or(table);
        let mut current_date = None;
        for row in body.select(&row_selector) {
            let cells: Vec<_> = row.select(&table_cell_selector).collect();
            if let Some(date) = row_date(&cells) {
                current_date = Some(date);
            }
            let Some(date) = current_date else {
                continue;
            };

            let mut column = 0usize;
            for cell in cells {
                if has_class(cell, "event") {
                    let hour = hours.get(column).copied().flatten();
                    if let Some(mark) = parse_mark(
                        cell,
                        date,
                        hour,
                        &types_by_id,
                        &type_regex,
                        &teacher_suffix_regex,
                        &course_code_regex,
                        &sup_selector,
                    ) {
                        report.marks.push(mark);
                    }
                }
                column = column.saturating_add(colspan(cell));
            }
        }
    }

    assign_keys(&mut report.marks);
    Ok(report)
}

fn type_id(element: ElementRef<'_>, regex: &Regex) -> Option<u64> {
    element.value().classes().find_map(|class| {
        regex
            .captures(class)
            .and_then(|captures| captures.get(1))
            .and_then(|id| id.as_str().parse().ok())
    })
}

fn element_text(element: ElementRef<'_>) -> String {
    element.text().collect::<String>().trim().to_owned()
}

fn has_class(element: ElementRef<'_>, expected: &str) -> bool {
    element.value().classes().any(|class| class == expected)
}

fn is_inside_legend(element: ElementRef<'_>) -> bool {
    element
        .ancestors()
        .filter_map(ElementRef::wrap)
        .any(|ancestor| ancestor.value().classes().any(|class| class == "legend"))
}

fn hour_columns(header: ElementRef<'_>, cell_selector: &Selector) -> Vec<Option<u32>> {
    let mut hours = Vec::new();
    for cell in header.select(cell_selector) {
        let text = element_text(cell);
        let hour = text.parse::<u32>().ok();
        hours.extend(std::iter::repeat(hour).take(colspan(cell)));
    }
    hours
}

fn colspan(element: ElementRef<'_>) -> usize {
    element
        .value()
        .attr("colspan")
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(1)
}

fn row_date(cells: &[ElementRef<'_>]) -> Option<NaiveDate> {
    cells
        .iter()
        .take(3)
        .find_map(|cell| NaiveDate::parse_from_str(&element_text(*cell), "%d.%m.%Y").ok())
}

fn parse_mark(
    cell: ElementRef<'_>,
    date: NaiveDate,
    hour: Option<u32>,
    types_by_id: &HashMap<u64, AttendanceMarkType>,
    type_regex: &Regex,
    teacher_suffix_regex: &Regex,
    course_code_regex: &Regex,
    sup_selector: &Selector,
) -> Option<AttendanceMark> {
    let id = type_id(cell, type_regex)?;
    let title = cell
        .value()
        .attr("title")
        .unwrap_or_default()
        .trim()
        .to_owned();
    let (course, name, comment, teacher, clarification) =
        parse_title(&title, teacher_suffix_regex, course_code_regex);
    let mark_type = types_by_id.get(&id).cloned().unwrap_or_else(|| {
        let name = name.clone().unwrap_or_default();
        AttendanceMarkType {
            id,
            code: name.clone(),
            description: name,
            color: None,
        }
    });
    let mut teacher_code = cell.text().collect::<String>();
    for sup in cell.select(sup_selector) {
        let footnote = sup.text().collect::<String>();
        if !footnote.is_empty() {
            teacher_code = teacher_code.replacen(&footnote, "", 1);
        }
    }
    let teacher_code = nonempty(teacher_code.trim().to_owned());

    Some(AttendanceMark {
        date,
        mark_type,
        title,
        name,
        hour,
        course,
        comment,
        teacher,
        teacher_code,
        clarification,
        key: String::new(),
    })
}

fn parse_title(
    title: &str,
    teacher_suffix: &Regex,
    course_code: &Regex,
) -> (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
) {
    let (body, teacher, clarification) = if let Some(captures) = teacher_suffix.captures(title) {
        (
            captures
                .name("body")
                .map(|value| value.as_str())
                .unwrap_or_default(),
            captures
                .name("teacher")
                .and_then(|value| nonempty(value.as_str().trim().to_owned())),
            captures
                .name("clarification")
                .and_then(|value| nonempty(value.as_str().trim().to_owned())),
        )
    } else {
        (title, None, None)
    };
    let mut segments: Vec<_> = body.split(';').map(str::trim).collect();
    let course = if segments.len() > 1 && course_code.is_match(segments[0]) {
        Some(segments.remove(0).to_owned())
    } else {
        None
    };
    let name = segments
        .first()
        .and_then(|value| nonempty((*value).to_owned()));
    let comment = if segments.len() > 1 {
        nonempty(segments[1..].join("; "))
    } else {
        None
    };
    (course, name, comment, teacher, clarification)
}

fn nonempty(value: String) -> Option<String> {
    let value = value.trim().to_owned();
    (!value.is_empty()).then_some(value)
}

fn assign_keys(marks: &mut [AttendanceMark]) {
    let mut occurrences = HashMap::<String, usize>::new();
    for mark in marks {
        let identity = mark.identity();
        let occurrence = occurrences.entry(identity.clone()).or_default();
        *occurrence += 1;
        mark.key = if *occurrence == 1 {
            identity
        } else {
            format!("{identity}#{}", occurrence)
        };
    }
}

fn format_finnish_date(date: NaiveDate) -> String {
    format!("{}.{}.{}", date.day(), date.month(), date.year())
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::{parse_attendance_html, AttendanceRange};

    fn fixture() -> String {
        include_str!("../tests/fixtures/attendance.html").to_owned()
    }

    #[test]
    fn parses_mark_types_and_lesson_marks() {
        let report = parse_attendance_html(&fixture()).expect("fixture parses");

        assert_eq!(report.types.len(), 2);
        assert_eq!(report.types[0].code, "A");
        assert_eq!(report.types[0].description, "Absence");
        assert_eq!(report.types[0].color.as_deref(), Some("#9191FF"));
        assert_eq!(report.marks.len(), 3);

        let absence = &report.marks[0];
        assert_eq!(absence.date, NaiveDate::from_ymd_opt(2026, 10, 28).unwrap());
        assert_eq!(absence.hour, Some(9));
        assert_eq!(absence.mark_type.id, 146);
        assert_eq!(absence.course.as_deref(), Some("ma05"));
        assert_eq!(absence.name.as_deref(), Some("Absence"));
        assert_eq!(absence.comment.as_deref(), Some("See nurse"));
        assert_eq!(absence.teacher.as_deref(), Some("Teacher One"));
        assert_eq!(absence.teacher_code.as_deref(), Some("t1"));
        assert_eq!(absence.key, "2026-10-28|9|146|ma05|t1|Absence");

        let continuation = &report.marks[1];
        assert_eq!(continuation.date, absence.date);
        assert_eq!(continuation.hour, Some(9));
        assert_eq!(continuation.teacher_code.as_deref(), Some("t2"));
        assert_eq!(continuation.mark_type.description, "Unknown");
    }

    #[test]
    fn duplicate_marks_get_distinct_stable_keys() {
        let html = r#"
            <table>
              <thead><tr><th colspan="2">Date</th><th>8</th></tr></thead>
              <tbody><tr><td>Mon</td><td>1.9.2025</td>
                <td class="event at-tp1" title="Attendance /Teacher">T</td>
              </tr><tr><td colspan="2"></td>
                <td class="event at-tp1" title="Attendance /Teacher">T</td>
              </tr></tbody>
            </table>"#;
        let report = parse_attendance_html(html).expect("fixture parses");

        assert_eq!(report.marks[0].key, "2025-09-01|8|1||T|Attendance");
        assert_eq!(report.marks[1].key, "2025-09-01|8|1||T|Attendance#2");
    }

    #[test]
    fn empty_or_unrecognized_html_is_tolerated() {
        let report = parse_attendance_html("<html><body>No attendance data</body></html>")
            .expect("empty page is valid");
        assert!(report.marks.is_empty());
        assert!(report.types.is_empty());
    }

    #[test]
    fn parses_attendance_range_query_values() {
        assert_eq!(
            AttendanceRange::default().query_params().unwrap(),
            vec![("range", "-4".to_owned())]
        );
        for (range, expected) in [
            (AttendanceRange::FourWeeks, "0"),
            (AttendanceRange::Autumn, "-1"),
            (AttendanceRange::Spring, "-2"),
            (AttendanceRange::Period(2), "2"),
        ] {
            assert_eq!(
                range.query_params().unwrap(),
                vec![("range", expected.to_owned())]
            );
        }
        assert_eq!(
            AttendanceRange::Custom {
                start: NaiveDate::from_ymd_opt(2026, 8, 1).unwrap(),
                end: NaiveDate::from_ymd_opt(2027, 7, 31).unwrap()
            }
            .query_params()
            .unwrap(),
            vec![
                ("range", "-3".to_owned()),
                ("first", "1.8.2026".to_owned()),
                ("last", "31.7.2027".to_owned())
            ]
        );
    }

    #[test]
    fn rejects_reversed_custom_range() {
        assert!(AttendanceRange::Custom {
            start: NaiveDate::from_ymd_opt(2027, 1, 1).unwrap(),
            end: NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()
        }
        .query_params()
        .is_err());
        assert!(AttendanceRange::Period(-3).query_params().is_err());
    }
}
