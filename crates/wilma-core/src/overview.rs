use std::collections::HashMap;

use chrono::{Local, NaiveDate};
use serde::Serialize;
use serde_json::Value;

use crate::WilmaError;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct CourseTeacher {
    pub id: Option<u64>,
    pub name: String,
    pub code: String,
}

impl CourseTeacher {
    pub fn display_name(&self) -> &str {
        if self.name.is_empty() {
            &self.code
        } else {
            &self.name
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Homework {
    pub date: NaiveDate,
    pub text: String,
    pub row: i64,
    pub group_id: Option<u64>,
    pub subject: String,
    pub course: String,
}

impl Homework {
    pub fn key(&self) -> String {
        let group_id = self
            .group_id
            .map_or_else(|| "None".to_owned(), |id| id.to_string());
        format!("{group_id}|{}|{}", self.row, self.date.format("%Y-%m-%d"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Exam {
    pub id: u64,
    pub date: NaiveDate,
    pub subject: String,
    pub course: String,
    pub name: String,
    pub info: Option<String>,
    pub grade: Option<String>,
    pub verbal_grade: Option<String>,
    pub seen: Option<NaiveDate>,
    pub course_id: Option<u64>,
    pub group_id: Option<u64>,
    pub teachers: Vec<CourseTeacher>,
}

impl Exam {
    pub fn graded(&self) -> bool {
        self.grade.is_some() || self.verbal_grade.is_some()
    }

    pub fn title(&self) -> String {
        if !self.name.is_empty() && self.name != self.subject {
            if self.subject.is_empty() {
                self.name.clone()
            } else {
                format!("{}: {}", self.subject, self.name)
            }
        } else if self.subject.is_empty() {
            self.course.clone()
        } else {
            self.subject.clone()
        }
    }

    pub fn teacher_names(&self) -> Vec<&str> {
        unique_names(self.teachers.iter().map(CourseTeacher::display_name))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Course {
    pub id: u64,
    pub name: String,
    pub code: String,
    pub caption: String,
    pub course_id: Option<u64>,
    pub start_date: Option<NaiveDate>,
    pub end_date: Option<NaiveDate>,
    pub committed: bool,
    pub active: bool,
    pub teachers: Vec<CourseTeacher>,
    pub homework: Vec<Homework>,
    pub exams: Vec<Exam>,
}

impl Course {
    pub fn teacher_names(&self) -> Vec<&str> {
        unique_names(self.teachers.iter().map(CourseTeacher::display_name))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Overview {
    pub courses: Vec<Course>,
    pub exams: Vec<Exam>,
    pub skipped_invalid_courses: usize,
    pub skipped_invalid_exams: usize,
    pub skipped_invalid_homework: usize,
}

impl Overview {
    pub fn homework(&self) -> Vec<&Homework> {
        let mut homework: Vec<_> = self
            .courses
            .iter()
            .flat_map(|course| course.homework.iter())
            .collect();
        homework.sort_by_key(|item| {
            (
                std::cmp::Reverse(item.date),
                std::cmp::Reverse(item.group_id.unwrap_or_default()),
                std::cmp::Reverse(item.row),
            )
        });
        homework
    }

    pub fn upcoming_exams(&self, today: NaiveDate) -> Vec<&Exam> {
        self.exams
            .iter()
            .filter(|exam| exam.date >= today)
            .collect()
    }

    pub fn graded_exams(&self) -> Vec<&Exam> {
        let mut exams: Vec<_> = self.exams.iter().filter(|exam| exam.graded()).collect();
        exams.sort_by_key(|exam| (std::cmp::Reverse(exam.date), std::cmp::Reverse(exam.id)));
        exams
    }
}

pub(crate) fn parse_overview(response: Value) -> Result<Overview, WilmaError> {
    let response = response.as_object().ok_or(WilmaError::UnexpectedResponse)?;
    let mut overview = Overview::default();

    if let Some(groups) = response.get("Groups").and_then(Value::as_array) {
        for group in groups {
            match parse_course(
                group,
                &mut overview.skipped_invalid_homework,
                &mut overview.skipped_invalid_exams,
            ) {
                Some(course) => overview.courses.push(course),
                None => overview.skipped_invalid_courses += 1,
            }
        }
    }

    let mut exams_by_id = HashMap::<u64, Exam>::new();
    for exam in overview.courses.iter().flat_map(|course| &course.exams) {
        exams_by_id.insert(exam.id, exam.clone());
    }
    if let Some(exams) = response.get("Exams").and_then(Value::as_array) {
        for exam in exams {
            let course_exam = integer_field(exam, "ExamId").and_then(|id| exams_by_id.get(&id));
            match parse_overview_exam(exam, course_exam) {
                Some(parsed) => {
                    exams_by_id.insert(parsed.id, parsed);
                }
                None => overview.skipped_invalid_exams += 1,
            }
        }
    }

    for course in &mut overview.courses {
        for exam in &mut course.exams {
            if let Some(merged) = exams_by_id.get(&exam.id) {
                *exam = merged.clone();
            }
        }
    }
    overview.exams = exams_by_id.into_values().collect();
    overview.exams.sort_by_key(|exam| (exam.date, exam.id));
    Ok(overview)
}

fn parse_course(
    value: &Value,
    skipped_homework: &mut usize,
    skipped_exams: &mut usize,
) -> Option<Course> {
    value.as_object()?;
    let id = integer_field(value, "Id")?;
    let name = text_field(value, "CourseName").unwrap_or_default();
    let caption = text_field(value, "Caption").unwrap_or_default();
    let mut homework = Vec::new();

    if let Some(entries) = value.get("Homework").and_then(Value::as_array) {
        for entry in entries {
            if entry.as_object().is_none() {
                *skipped_homework += 1;
                continue;
            }
            let Some(text) = text_field(entry, "Homework") else {
                continue;
            };
            let Some(date) = date_field(entry, "Date") else {
                *skipped_homework += 1;
                continue;
            };
            homework.push(Homework {
                date,
                text,
                row: entry
                    .get("RowNumber")
                    .and_then(Value::as_i64)
                    .unwrap_or_default(),
                group_id: Some(id),
                subject: name.clone(),
                course: caption.clone(),
            });
        }
    }
    homework.sort_by_key(|item| (std::cmp::Reverse(item.date), std::cmp::Reverse(item.row)));

    let mut exams = Vec::new();
    if let Some(entries) = value.get("Exams").and_then(Value::as_array) {
        for entry in entries {
            match parse_course_exam(entry, id, integer_field(value, "CourseId"), &name, &caption) {
                Some(exam) => exams.push(exam),
                None => *skipped_exams += 1,
            }
        }
    }

    let start_date = date_field(value, "StartDate");
    let end_date = date_field(value, "EndDate");
    let committed = value
        .get("Committed")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    Some(Course {
        id,
        name,
        code: text_field(value, "CourseCode").unwrap_or_default(),
        caption,
        course_id: integer_field(value, "CourseId"),
        start_date,
        end_date,
        committed,
        active: course_active_on(start_date, end_date, committed, Local::now().date_naive()),
        teachers: parse_teachers(value.get("Teachers")),
        homework,
        exams,
    })
}

fn course_active_on(
    start_date: Option<NaiveDate>,
    end_date: Option<NaiveDate>,
    committed: bool,
    today: NaiveDate,
) -> bool {
    if start_date.is_none() && end_date.is_none() {
        return committed;
    }

    start_date.is_none_or(|start_date| start_date <= today)
        && end_date.is_none_or(|end_date| end_date >= today)
}

fn parse_course_exam(
    value: &Value,
    group_id: u64,
    course_id: Option<u64>,
    subject: &str,
    course: &str,
) -> Option<Exam> {
    value.as_object()?;
    Some(Exam {
        id: integer_field(value, "Id")?,
        date: date_field(value, "Date")?,
        subject: subject.to_owned(),
        course: course.to_owned(),
        name: text_field(value, "Name").unwrap_or_default(),
        info: text_field(value, "Info"),
        grade: text_field(value, "Grade"),
        verbal_grade: text_field(value, "VerbalGrade"),
        seen: None,
        course_id,
        group_id: Some(group_id),
        teachers: Vec::new(),
    })
}

fn parse_overview_exam(value: &Value, from_course: Option<&Exam>) -> Option<Exam> {
    value.as_object()?;
    let id = integer_field(value, "ExamId")?;
    let date = date_field(value, "Date").or_else(|| from_course.map(|exam| exam.date))?;
    Some(Exam {
        id,
        date,
        subject: text_field(value, "CourseTitle")
            .or_else(|| from_course.map(|exam| exam.subject.clone()))
            .unwrap_or_default(),
        course: text_field(value, "Course")
            .or_else(|| from_course.map(|exam| exam.course.clone()))
            .unwrap_or_default(),
        name: text_field(value, "Name")
            .or_else(|| from_course.map(|exam| exam.name.clone()))
            .unwrap_or_default(),
        info: text_field(value, "Info").or_else(|| from_course.and_then(|exam| exam.info.clone())),
        grade: text_field(value, "Grade")
            .or_else(|| from_course.and_then(|exam| exam.grade.clone())),
        verbal_grade: text_field(value, "VerbalGrade")
            .or_else(|| from_course.and_then(|exam| exam.verbal_grade.clone())),
        seen: date_field(value, "ExamSeen"),
        course_id: integer_field(value, "CourseId")
            .or_else(|| from_course.and_then(|exam| exam.course_id)),
        group_id: integer_field(value, "Id").or_else(|| from_course.and_then(|exam| exam.group_id)),
        teachers: parse_teachers(value.get("Teachers")),
    })
}

fn parse_teachers(value: Option<&Value>) -> Vec<CourseTeacher> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|teacher| {
            teacher.as_object()?;
            Some(CourseTeacher {
                id: integer_field(teacher, "TeacherId"),
                name: text_field(teacher, "TeacherName").unwrap_or_default(),
                code: text_field(teacher, "TeacherCode").unwrap_or_default(),
            })
        })
        .collect()
}

fn integer_field(value: &Value, field: &str) -> Option<u64> {
    value.get(field).and_then(Value::as_u64)
}

fn text_field(value: &Value, field: &str) -> Option<String> {
    normalize_text(value.get(field)?.as_str()?)
}

fn normalize_text(value: &str) -> Option<String> {
    let value = value
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n");
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

fn date_field(value: &Value, field: &str) -> Option<NaiveDate> {
    parse_date(value.get(field)?.as_str()?)
}

fn parse_date(value: &str) -> Option<NaiveDate> {
    let value = value.trim();
    if value.contains('.') {
        let mut parts = value.split('.');
        let day = parts.next()?.parse().ok()?;
        let month = parts.next()?.parse().ok()?;
        let year = parts.next()?.parse().ok()?;
        return NaiveDate::from_ymd_opt(year, month, day);
    }
    let date = value.get(..10)?;
    NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()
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
    use chrono::NaiveDate;
    use serde_json::Value;

    use super::{course_active_on, parse_overview};
    use crate::WilmaError;

    #[test]
    fn course_activity_uses_current_dates_instead_of_commitment_flag() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 5).expect("valid date");
        let start = NaiveDate::from_ymd_opt(2026, 8, 11);
        let end = NaiveDate::from_ymd_opt(2027, 2, 19);

        assert!(course_active_on(start, end, false, today));
        assert!(!course_active_on(
            Some(NaiveDate::from_ymd_opt(2027, 1, 1).expect("valid date")),
            end,
            true,
            today
        ));
        assert!(!course_active_on(
            start,
            Some(NaiveDate::from_ymd_opt(2026, 11, 30).expect("valid date")),
            true,
            today
        ));
        assert!(course_active_on(None, None, true, today));
        assert!(!course_active_on(None, None, false, today));
    }

    #[test]
    fn parses_courses_homework_and_merges_exams() {
        let overview = parse_overview(
            serde_json::from_str(include_str!("../tests/fixtures/overview.json"))
                .expect("fixture JSON is valid"),
        )
        .expect("overview parses");

        assert_eq!(overview.courses.len(), 2);
        assert_eq!(
            overview
                .exams
                .iter()
                .map(|exam| exam.id)
                .collect::<Vec<_>>(),
            vec![501, 502, 503]
        );
        let mathematics = &overview.courses[0];
        assert_eq!(mathematics.name, "Mathematics");
        assert_eq!(mathematics.code, "m1");
        assert_eq!(mathematics.caption, "m m1");
        assert!(!mathematics.committed);
        assert_eq!(mathematics.teacher_names(), vec!["Teacher One"]);
        assert_eq!(mathematics.homework[0].text, "Page 20");
        assert_eq!(mathematics.homework[1].text, "Page 12\nReview");
        assert_eq!(mathematics.homework[0].key(), "11|4|2026-10-26");

        let merged_exam = &overview.exams[0];
        assert_eq!(merged_exam.id, 501);
        assert_eq!(
            merged_exam.date,
            NaiveDate::from_ymd_opt(2026, 9, 24).expect("valid date")
        );
        assert_eq!(merged_exam.verbal_grade.as_deref(), Some("Excellent"));
        assert_eq!(merged_exam.seen, NaiveDate::from_ymd_opt(2026, 10, 23));
        assert_eq!(merged_exam.info.as_deref(), Some("Unit 1\nReview tables"));
        assert!(merged_exam.graded());
        assert_eq!(merged_exam.teacher_names(), vec!["Teacher One"]);
        assert_eq!(merged_exam.title(), "Mathematics");

        let course_only_exam = &overview.exams[2];
        assert_eq!(course_only_exam.title(), "Mathematics: Final exam");
        assert!(!course_only_exam.graded());
        assert_eq!(
            overview
                .upcoming_exams(NaiveDate::from_ymd_opt(2026, 11, 12).expect("valid date"))
                .iter()
                .map(|exam| exam.id)
                .collect::<Vec<_>>(),
            vec![502, 503]
        );
        assert_eq!(overview.graded_exams()[0].id, 501);
        assert_eq!(
            overview
                .homework()
                .iter()
                .map(|homework| (homework.subject.as_str(), homework.text.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("Swedish", "Read chapter 8"),
                ("Mathematics", "Page 20"),
                ("Mathematics", "Page 12\nReview")
            ]
        );
        assert_eq!(overview.skipped_invalid_courses, 1);
        assert_eq!(overview.skipped_invalid_exams, 2);
        assert_eq!(overview.skipped_invalid_homework, 1);
    }

    #[test]
    fn tolerates_missing_fields_and_skips_malformed_items() {
        let overview = parse_overview(serde_json::json!({
            "Groups": [
                {"Id": 1, "CourseName": "Course", "Homework": [{"Date": "bad", "Homework": "x"}]},
                {"CourseName": "No group ID"},
                null
            ],
            "Exams": [
                {"ExamId": 2, "Date": "2026-09-24"},
                {"ExamId": 3, "Date": "bad"}
            ],
            "UnknownFutureField": true
        }))
        .expect("tolerant overview parses");

        assert_eq!(overview.courses.len(), 1);
        assert_eq!(overview.courses[0].teachers.len(), 0);
        assert_eq!(overview.exams.len(), 1);
        assert_eq!(overview.skipped_invalid_courses, 2);
        assert_eq!(overview.skipped_invalid_exams, 1);
        assert_eq!(overview.skipped_invalid_homework, 1);
    }

    #[test]
    fn tolerates_empty_or_unrecognized_optional_sections() {
        let overview = parse_overview(serde_json::json!({
            "Groups": "unexpected",
            "Exams": null
        }))
        .expect("empty overview parses");

        assert!(overview.courses.is_empty());
        assert!(overview.exams.is_empty());
        assert!(overview.homework().is_empty());
    }

    #[test]
    fn rejects_non_object_overview_response() {
        assert!(matches!(
            parse_overview(Value::Null),
            Err(WilmaError::UnexpectedResponse)
        ));
    }
}
