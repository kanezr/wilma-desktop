mod attendance;
mod bulletins;
mod client;
mod error;
mod messages;
mod models;
mod overview;
mod schedule;

pub use attendance::{AttendanceMark, AttendanceMarkType, AttendanceRange, AttendanceReport};
pub use bulletins::{Bulletin, BulletinSection};
pub use client::{Credentials, WilmaClient};
pub use error::WilmaError;
pub use messages::{PrintableMessage, PrintableMessageReply};
pub use models::{Message, MessageFolder, MessageList, Role, School};
pub use overview::{Course, CourseTeacher, Exam, Homework, Overview};
pub use schedule::{Lesson, ScheduleGroup, ScheduleRoom, ScheduleTeacher, Term, WeekSchedule};
