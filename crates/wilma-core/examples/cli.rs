use std::io::{self, Write};

use chrono::NaiveDate;
use rpassword::prompt_password;
use wilma_core::{AttendanceRange, Credentials, MessageFolder, Role, WilmaClient};

#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        eprintln!("Wilma CLI: {error}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let base_url = args
        .next()
        .ok_or("Usage: cargo run -p wilma-core --example cli -- https://school.inschool.fi [messages [folder] | schedule YYYY-MM-DD | overview | grades | attendance | news | news-detail ID]")?;
    let command = parse_command(args)?;

    println!(
        "Wilma permits one active session per account. Logging in may sign out your browser, \
         phone app, or Classic Wilma session."
    );
    print!("Continue with native login? [y/N]: ");
    io::stdout().flush()?;
    let mut confirmation = String::new();
    io::stdin().read_line(&mut confirmation)?;
    if !matches!(
        confirmation.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ) {
        println!("Login cancelled.");
        return Ok(());
    }

    print!("Wilma username: ");
    io::stdout().flush()?;
    let mut username = String::new();
    io::stdin().read_line(&mut username)?;
    let username = username.trim().to_owned();
    let password = prompt_password("Wilma password: ")?;
    let credentials = Credentials::new(username, password);
    let mut client = WilmaClient::with_credentials(&base_url, credentials)?;

    client.login().await?;
    let roles = client.get_roles().await?;
    let student_roles: Vec<_> = roles.iter().filter(|role| role.is_student_role()).collect();
    let role_candidates = selectable_roles(&roles);
    let role_label = if student_roles.is_empty() {
        "account roles"
    } else {
        "student roles"
    };
    let accountless_message_command = command.allows_account_level_message_list();
    let selected_role = match role_candidates.as_slice() {
        [] => None,
        [role] => {
            println!("Selected role: {}", role.name);
            Some(*role)
        }
        candidates => {
            println!("Available {role_label}:");
            for (index, role) in candidates.iter().enumerate() {
                println!("{}. {}", index + 1, role.name);
            }
            print!("Select a role: ");
            io::stdout().flush()?;
            let mut choice = String::new();
            io::stdin().read_line(&mut choice)?;
            let index: usize = choice.trim().parse()?;
            Some(
                *candidates
                    .get(index.checked_sub(1).ok_or("Select a listed role number.")?)
                    .ok_or("Select a listed role number.")?,
            )
        }
    };
    let selected_user_id = selected_role
        .and_then(Role::user_id)
        .or_else(|| client.user_id())
        .map(str::to_owned);
    if selected_user_id.is_none() {
        if accountless_message_command {
            println!("No role URL ID is available; using the account-level message list.");
        } else if !matches!(
            &command,
            CliCommand::Overview | CliCommand::Grades | CliCommand::Attendance
        ) && (!matches!(&command, CliCommand::Schedule(_)) || selected_role.is_none())
        {
            return Err(
                "This command needs a supported Wilma account or student identifier. No request was sent.".into(),
            );
        }
    }

    match command {
        CliCommand::Messages(folder) => {
            let messages = client
                .get_messages(folder, selected_user_id.as_deref())
                .await?;
            println!("{} message(s) in {folder:?}.", messages.messages.len());
            for message in messages.messages {
                let timestamp = message
                    .timestamp
                    .map(|value| value.format("%Y-%m-%d %H:%M").to_string())
                    .unwrap_or_else(|| "time unavailable".to_owned());
                let read_status = read_status_label(message.status);
                println!(
                    "{} | {} | {} | {} | {}",
                    message.id, timestamp, read_status, message.sender, message.subject
                );
            }
            if messages.skipped_invalid_items > 0 {
                eprintln!(
                    "Skipped {} message item(s) with invalid required fields.",
                    messages.skipped_invalid_items
                );
            }
        }
        CliCommand::Schedule(day) => {
            let schedule = if let Some(role) = selected_role {
                client.get_schedule_for_student(day, role).await?
            } else {
                client
                    .get_schedule(day, selected_user_id.as_deref())
                    .await?
            };
            let week_end = schedule
                .week_end()
                .ok_or("Schedule week end is out of range.")?;
            println!("Schedule for {} through {}:", schedule.week_start, week_end);
            for lesson in schedule.lessons {
                println!(
                    "{} {}-{} | {} | teachers: {} | rooms: {}",
                    lesson.date,
                    lesson.start,
                    lesson.end,
                    lesson.subject(),
                    lesson.teachers().join(", "),
                    lesson.rooms().join(", ")
                );
            }
            for term in schedule.terms {
                println!(
                    "Term: {} ({} through {})",
                    term.name, term.start_date, term.end_date
                );
            }
        }
        CliCommand::Overview => {
            let overview = client.get_overview(selected_user_id.as_deref()).await?;
            println!("{} course(s):", overview.courses.len());
            for course in &overview.courses {
                println!(
                    "{} | {} | teachers: {}",
                    course.id,
                    course.caption,
                    course.teacher_names().join(", ")
                );
            }

            let homework = overview.homework();
            println!("\n{} homework item(s):", homework.len());
            for item in homework {
                println!("{} | {} | {}", item.date, item.course, item.text);
            }

            println!("\n{} exam(s):", overview.exams.len());
            for exam in &overview.exams {
                let grade = exam
                    .grade
                    .as_deref()
                    .or(exam.verbal_grade.as_deref())
                    .unwrap_or("not graded");
                println!("{} | {} | {}", exam.date, exam.title(), grade);
            }
            if overview.skipped_invalid_courses > 0
                || overview.skipped_invalid_exams > 0
                || overview.skipped_invalid_homework > 0
            {
                eprintln!(
                    "Skipped invalid overview items: {} course(s), {} exam(s), {} homework item(s).",
                    overview.skipped_invalid_courses,
                    overview.skipped_invalid_exams,
                    overview.skipped_invalid_homework
                );
            }
        }
        CliCommand::Grades => {
            let overview = client.get_overview(selected_user_id.as_deref()).await?;
            let grades = overview.graded_exams();
            println!("{} graded exam(s):", grades.len());
            for exam in grades {
                let grade = exam
                    .grade
                    .as_deref()
                    .or(exam.verbal_grade.as_deref())
                    .unwrap_or("grade unavailable");
                println!("{} | {} | {}", exam.date, exam.title(), grade);
            }
        }
        CliCommand::Attendance => {
            let report = client
                .get_attendance(AttendanceRange::default(), selected_user_id.as_deref())
                .await?;
            println!(
                "{} lesson mark(s), {} mark type(s):",
                report.marks.len(),
                report.types.len()
            );
            for mark in report.marks {
                let hour = mark.hour.map_or_else(
                    || "hour unavailable".to_owned(),
                    |hour| format!("hour {hour}"),
                );
                println!(
                    "{} | {} | {} | {} | {}",
                    mark.key, mark.date, hour, mark.mark_type.code, mark.title
                );
            }
        }
        CliCommand::News => {
            let bulletins = client.get_bulletins(selected_user_id.as_deref()).await?;
            println!("{} bulletin(s):", bulletins.len());
            for bulletin in bulletins {
                println!(
                    "{} | {} | {} | {}",
                    bulletin.id,
                    bulletin
                        .date
                        .map_or_else(|| "date unavailable".to_owned(), |d| d.to_string()),
                    bulletin.title,
                    bulletin
                        .author
                        .unwrap_or_else(|| "author unavailable".to_owned())
                );
            }
        }
        CliCommand::NewsDetail(id) => {
            let bulletin = client.get_bulletin(id, selected_user_id.as_deref()).await?;
            println!("{}", bulletin.title);
            if let Some(date) = bulletin.date {
                println!("Date: {date}");
            }
            if let Some(author) = bulletin.author {
                println!("Author: {author}");
            }
            if let Some(content) = bulletin.content {
                println!("\n{content}");
            }
        }
    }
    drop(client);
    Ok(())
}

enum CliCommand {
    Messages(MessageFolder),
    Schedule(NaiveDate),
    Overview,
    Grades,
    Attendance,
    News,
    NewsDetail(u64),
}

impl CliCommand {
    fn allows_account_level_message_list(&self) -> bool {
        matches!(self, Self::Messages(_))
    }
}

fn parse_command(
    mut args: impl Iterator<Item = String>,
) -> Result<CliCommand, Box<dyn std::error::Error>> {
    let command = args.next().unwrap_or_else(|| "messages".to_owned());
    let parsed = match command.as_str() {
        "messages" => {
            CliCommand::Messages(parse_folder(args.next().as_deref().unwrap_or("inbox"))?)
        }
        "schedule" => {
            let day = args
                .next()
                .ok_or("Schedule command requires a date (YYYY-MM-DD).")?;
            CliCommand::Schedule(NaiveDate::parse_from_str(&day, "%Y-%m-%d")?)
        }
        "overview" => CliCommand::Overview,
        "grades" => CliCommand::Grades,
        "attendance" => CliCommand::Attendance,
        "news" => CliCommand::News,
        "news-detail" => {
            let id = args.next().ok_or("News-detail command requires an ID.")?;
            CliCommand::NewsDetail(id.parse()?)
        }
        folder => CliCommand::Messages(parse_folder(folder)?),
    };
    if args.next().is_some() {
        return Err("Unexpected command-line argument.".into());
    }
    Ok(parsed)
}

fn parse_folder(value: &str) -> Result<MessageFolder, Box<dyn std::error::Error>> {
    match value {
        "inbox" => Ok(MessageFolder::Inbox),
        "archive" => Ok(MessageFolder::Archive),
        "outbox" => Ok(MessageFolder::Outbox),
        "drafts" => Ok(MessageFolder::Drafts),
        "appointments" => Ok(MessageFolder::Appointments),
        _ => Err("Folder must be inbox, archive, outbox, drafts, or appointments.".into()),
    }
}

fn read_status_label(status: Option<i64>) -> &'static str {
    match status {
        Some(1) => "unread",
        Some(0) | None => "read",
        _ => "unknown",
    }
}

fn selectable_roles(roles: &[Role]) -> Vec<&Role> {
    let students: Vec<_> = roles.iter().filter(|role| role.is_student_role()).collect();
    if students.is_empty() {
        roles
            .iter()
            .filter(|role| role.user_id().is_some())
            .collect()
    } else {
        students
    }
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;
    use wilma_core::{MessageFolder, Role};

    use super::{parse_command, read_status_label, selectable_roles, CliCommand};

    #[test]
    fn prefers_student_roles_and_falls_back_to_any_addressable_role() {
        let roles = vec![
            Role {
                name: "Teacher".to_owned(),
                role_type: "teacher".to_owned(),
                slug: "/!111".to_owned(),
                ..Role::default()
            },
            Role {
                name: "Student".to_owned(),
                role_type: "guardian".to_owned(),
                slug: "/!222".to_owned(),
                ..Role::default()
            },
        ];
        assert_eq!(
            selectable_roles(&roles)
                .iter()
                .map(|role| role.user_id())
                .collect::<Vec<_>>(),
            vec![Some("!222")]
        );

        let roles = vec![roles[0].clone()];
        assert_eq!(
            selectable_roles(&roles)
                .iter()
                .map(|role| role.user_id())
                .collect::<Vec<_>>(),
            vec![Some("!111")]
        );

        let roles = vec![Role {
            name: "Slugless student".to_owned(),
            role_type: "student".to_owned(),
            primus_id: Some(333),
            ..Role::default()
        }];
        assert_eq!(
            selectable_roles(&roles)
                .iter()
                .map(|role| (role.user_id(), role.primus_id))
                .collect::<Vec<_>>(),
            vec![(None, Some(333))]
        );
    }

    #[test]
    fn missing_status_is_read_but_unrecognized_values_stay_unknown() {
        assert_eq!(read_status_label(Some(1)), "unread");
        assert_eq!(read_status_label(Some(0)), "read");
        assert_eq!(read_status_label(None), "read");
        assert_eq!(read_status_label(Some(2)), "unknown");
    }

    #[test]
    fn parses_schedule_and_legacy_message_commands() {
        let command = parse_command(["schedule", "2026-11-04"].into_iter().map(str::to_owned))
            .expect("schedule command parses");
        assert!(matches!(
            &command,
            CliCommand::Schedule(day)
                if *day == NaiveDate::from_ymd_opt(2026, 11, 4).expect("valid date")
        ));
        assert!(!command.allows_account_level_message_list());

        let command = parse_command(["archive"].into_iter().map(str::to_owned))
            .expect("legacy folder parses");
        assert!(matches!(
            &command,
            CliCommand::Messages(MessageFolder::Archive)
        ));
        assert!(command.allows_account_level_message_list());

        assert!(matches!(
            parse_command(["overview"].into_iter().map(str::to_owned))
                .expect("overview command parses"),
            CliCommand::Overview
        ));
        assert!(matches!(
            parse_command(["grades"].into_iter().map(str::to_owned))
                .expect("grades command parses"),
            CliCommand::Grades
        ));
        assert!(matches!(
            parse_command(["attendance"].into_iter().map(str::to_owned))
                .expect("attendance command parses"),
            CliCommand::Attendance
        ));
    }
}
