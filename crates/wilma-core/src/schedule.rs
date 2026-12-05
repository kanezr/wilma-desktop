use chrono::{Datelike, Duration, NaiveDate, NaiveTime};
use serde::Serialize;
use serde_json::Value;

use crate::WilmaError;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Term {
    pub name: String,
    pub start_date: NaiveDate,
    pub end_date: NaiveDate,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ScheduleTeacher {
    pub id: Option<u64>,
    pub caption: String,
    pub long_caption: String,
}

impl ScheduleTeacher {
    pub fn name(&self) -> &str {
        if self.long_caption.is_empty() {
            &self.caption
        } else {
            &self.long_caption
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ScheduleRoom {
    pub id: Option<u64>,
    pub caption: String,
    pub long_caption: String,
}

impl ScheduleRoom {
    pub fn name(&self) -> &str {
        if self.caption.is_empty() {
            &self.long_caption
        } else {
            &self.caption
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ScheduleGroup {
    pub id: Option<u64>,
    pub course_id: Option<u64>,
    pub short_caption: String,
    pub caption: String,
    pub full_caption: String,
    pub class_name: Option<String>,
    pub teachers: Vec<ScheduleTeacher>,
    pub rooms: Vec<ScheduleRoom>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Lesson {
    pub date: NaiveDate,
    pub start: NaiveTime,
    pub end: NaiveTime,
    pub groups: Vec<ScheduleGroup>,
    pub class_name: Option<String>,
    pub color: Option<String>,
    pub reservation_id: Option<u64>,
    pub schedule_id: Option<u64>,
}

impl Lesson {
    pub fn subject(&self) -> String {
        self.groups
            .iter()
            .map(|group| {
                if group.caption.is_empty() {
                    group.short_caption.as_str()
                } else {
                    group.caption.as_str()
                }
            })
            .filter(|caption| !caption.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub fn teachers(&self) -> Vec<&str> {
        unique_names(
            self.groups
                .iter()
                .flat_map(|group| group.teachers.iter().map(ScheduleTeacher::name)),
        )
    }

    pub fn rooms(&self) -> Vec<&str> {
        unique_names(
            self.groups
                .iter()
                .flat_map(|group| group.rooms.iter().map(ScheduleRoom::name)),
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WeekSchedule {
    pub week_start: NaiveDate,
    pub lessons: Vec<Lesson>,
    pub terms: Vec<Term>,
    pub skipped_invalid_lessons: usize,
    pub skipped_invalid_terms: usize,
}

impl WeekSchedule {
    pub fn week_end(&self) -> Option<NaiveDate> {
        self.week_start.checked_add_signed(Duration::days(6))
    }

    pub fn lessons_on(&self, day: NaiveDate) -> Vec<&Lesson> {
        self.lessons
            .iter()
            .filter(|lesson| lesson.date == day)
            .collect()
    }
}

pub(crate) fn parse_schedule(
    response: Value,
    requested_day: NaiveDate,
) -> Result<WeekSchedule, WilmaError> {
    let response = response.as_object().ok_or(WilmaError::UnexpectedResponse)?;
    let week_start = requested_day
        .checked_sub_signed(Duration::days(i64::from(
            requested_day.weekday().num_days_from_monday(),
        )))
        .ok_or(WilmaError::InvalidScheduleDate)?;
    week_start
        .checked_add_signed(Duration::days(6))
        .ok_or(WilmaError::InvalidScheduleDate)?;

    let mut schedule = WeekSchedule {
        week_start,
        lessons: Vec::new(),
        terms: Vec::new(),
        skipped_invalid_lessons: 0,
        skipped_invalid_terms: 0,
    };

    match response.get("Schedule") {
        None | Some(Value::Null) => {}
        Some(Value::Array(entries)) => {
            for entry in entries {
                match parse_lesson(entry, week_start) {
                    Some(lesson) => schedule.lessons.push(lesson),
                    None => schedule.skipped_invalid_lessons += 1,
                }
            }
        }
        Some(_) => return Err(WilmaError::UnexpectedResponse),
    }

    match response.get("Terms") {
        None | Some(Value::Null) => {}
        Some(Value::Array(entries)) => {
            for entry in entries {
                match parse_term(entry) {
                    Some(term) => schedule.terms.push(term),
                    None => schedule.skipped_invalid_terms += 1,
                }
            }
        }
        Some(_) => return Err(WilmaError::UnexpectedResponse),
    }

    schedule
        .lessons
        .sort_by_key(|lesson| (lesson.date, lesson.start));
    Ok(schedule)
}

fn parse_lesson(value: &Value, week_start: NaiveDate) -> Option<Lesson> {
    let day = value.get("Day")?.as_u64()?;
    if !(1..=7).contains(&day) {
        return None;
    }
    let start = parse_time(value.get("Start")?.as_str()?)?;
    let end = parse_time(value.get("End")?.as_str()?)?;
    let date = week_start.checked_add_signed(Duration::days(i64::try_from(day - 1).ok()?))?;

    Some(Lesson {
        date,
        start,
        end,
        groups: value
            .get("Groups")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(parse_group)
            .collect(),
        class_name: string_field(value, "Class"),
        color: string_field(value, "Color"),
        reservation_id: integer_field(value, "ReservationID"),
        schedule_id: integer_field(value, "ScheduleID"),
    })
}

fn parse_group(value: &Value) -> Option<ScheduleGroup> {
    value.as_object()?;
    Some(ScheduleGroup {
        id: integer_field(value, "Id"),
        course_id: integer_field(value, "CourseId"),
        short_caption: string_field(value, "ShortCaption").unwrap_or_default(),
        caption: string_field(value, "Caption").unwrap_or_default(),
        full_caption: string_field(value, "FullCaption").unwrap_or_default(),
        class_name: string_field(value, "Class"),
        teachers: value
            .get("Teachers")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(parse_teacher)
            .collect(),
        rooms: value
            .get("Rooms")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(parse_room)
            .collect(),
    })
}

fn parse_teacher(value: &Value) -> Option<ScheduleTeacher> {
    value.as_object()?;
    Some(ScheduleTeacher {
        id: integer_field(value, "Id"),
        caption: string_field(value, "Caption").unwrap_or_default(),
        long_caption: string_field(value, "LongCaption").unwrap_or_default(),
    })
}

fn parse_room(value: &Value) -> Option<ScheduleRoom> {
    value.as_object()?;
    Some(ScheduleRoom {
        id: integer_field(value, "Id"),
        caption: string_field(value, "Caption").unwrap_or_default(),
        long_caption: string_field(value, "LongCaption").unwrap_or_default(),
    })
}

fn parse_term(value: &Value) -> Option<Term> {
    value.as_object()?;
    Some(Term {
        name: string_field(value, "Name").unwrap_or_default(),
        start_date: parse_date(value.get("StartDate")?.as_str()?)?,
        end_date: parse_date(value.get("EndDate")?.as_str()?)?,
    })
}

fn parse_time(value: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(value, "%H:%M")
        .or_else(|_| NaiveTime::parse_from_str(value, "%H:%M:%S"))
        .ok()
}

fn parse_date(value: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()
}

fn integer_field(value: &Value, field: &str) -> Option<u64> {
    value.get(field).and_then(Value::as_u64)
}

fn string_field(value: &Value, field: &str) -> Option<String> {
    value.get(field).and_then(Value::as_str).map(str::to_owned)
}

fn unique_names<'a>(names: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut unique = Vec::new();
    for name in names.filter(|name| !name.is_empty()) {
        if !unique.contains(&name) {
            unique.push(name);
        }
    }
    unique
}

#[cfg(test)]
mod tests {
    use chrono::{NaiveDate, NaiveTime};
    use serde_json::Value;

    use super::parse_schedule;
    use crate::WilmaError;

    fn parse(contents: &str) -> Value {
        serde_json::from_str(contents).expect("test JSON is valid")
    }

    #[test]
    fn parses_sorted_week_lessons_groups_and_terms() {
        let response = parse(
            r##"{
                "Schedule": [
                    {
                        "Day": 2, "Start": "10:00", "End": "10:45",
                        "Groups": [{"Id": 7, "Caption": "Math"}]
                    },
                    {
                        "Day": 1, "Start": "09:15", "End": "10:00",
                        "Color": "#A6CAF0",
                        "Groups": [{
                            "Id": 8, "ShortCaption": "sv", "Caption": "Swedish",
                            "Teachers": [
                                {"Id": 1, "LongCaption": "Teacher One"},
                                {"Id": 2, "Caption": "Teacher Two"}
                            ],
                            "Rooms": [{"Id": 3, "Caption": "419", "LongCaption": "Room 419"}]
                        }]
                    }
                ],
                "Terms": [{
                    "Name": "Term 1",
                    "StartDate": "2026-08-11",
                    "EndDate": "2027-02-19"
                }],
                "UnknownFutureField": true
            }"##,
        );
        let week = parse_schedule(
            response,
            NaiveDate::from_ymd_opt(2026, 11, 4).expect("valid date"),
        )
        .expect("schedule parses");

        assert_eq!(
            week.week_start,
            NaiveDate::from_ymd_opt(2026, 11, 2).expect("valid date")
        );
        assert_eq!(
            week.week_end(),
            Some(NaiveDate::from_ymd_opt(2026, 11, 8).expect("valid date"))
        );
        assert_eq!(week.lessons.len(), 2);
        assert_eq!(week.lessons[0].subject(), "Swedish");
        assert_eq!(
            week.lessons[0].start,
            NaiveTime::from_hms_opt(9, 15, 0).expect("valid time")
        );
        assert_eq!(
            week.lessons[0].teachers(),
            vec!["Teacher One", "Teacher Two"]
        );
        assert_eq!(week.lessons[0].rooms(), vec!["419"]);
        assert_eq!(week.lessons[1].subject(), "Math");
        assert_eq!(week.terms[0].name, "Term 1");
        assert_eq!(week.skipped_invalid_lessons, 0);
        assert_eq!(week.skipped_invalid_terms, 0);
    }

    #[test]
    fn resolves_sunday_to_the_monday_of_its_week() {
        let week = parse_schedule(
            serde_json::json!({"Schedule": []}),
            NaiveDate::from_ymd_opt(2026, 11, 8).expect("valid date"),
        )
        .expect("empty schedule parses");

        assert_eq!(
            week.week_start,
            NaiveDate::from_ymd_opt(2026, 11, 2).expect("valid date")
        );
        assert!(week.lessons_on(week.week_start).is_empty());
        assert!(week.terms.is_empty());
    }

    #[test]
    fn skips_invalid_optional_entries_and_tolerates_missing_arrays() {
        let week = parse_schedule(
            serde_json::json!({
                "Schedule": [
                    {"Day": 8, "Start": "09:00", "End": "10:00"},
                    {"Day": 1, "Start": "bad", "End": "10:00"},
                    {"Day": 1, "Start": "09:00", "End": "10:00", "Groups": [null]}
                ],
                "Terms": [{"Name": "Incomplete"}]
            }),
            NaiveDate::from_ymd_opt(2026, 11, 4).expect("valid date"),
        )
        .expect("tolerant schedule parses");

        assert_eq!(week.lessons.len(), 1);
        assert_eq!(week.lessons[0].groups.len(), 0);
        assert_eq!(week.skipped_invalid_lessons, 2);
        assert_eq!(week.skipped_invalid_terms, 1);
    }

    #[test]
    fn rejects_non_object_or_wrongly_typed_schedule_envelopes() {
        assert!(matches!(
            parse_schedule(
                Value::Null,
                NaiveDate::from_ymd_opt(2026, 11, 4).expect("valid date")
            ),
            Err(WilmaError::UnexpectedResponse)
        ));
        assert!(matches!(
            parse_schedule(
                serde_json::json!({"Schedule": "not a list"}),
                NaiveDate::from_ymd_opt(2026, 11, 4).expect("valid date")
            ),
            Err(WilmaError::UnexpectedResponse)
        ));
    }
}
