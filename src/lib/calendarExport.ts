import type { WilmaExam, WilmaHomework, WilmaLesson } from "./tauri";

interface CalendarExportInput {
  lessons: readonly WilmaLesson[];
  exams: readonly WilmaExam[];
  homework: readonly WilmaHomework[];
  lessonFallback: string;
  examLabel: string;
  homeworkLabel: string;
  now?: Date;
}

interface CalendarEvent {
  uid: string;
  start: string;
  end: string;
  allDay: boolean;
  summary: string;
  description?: string;
  location?: string;
}

function validDate(value: string): boolean {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(value)) return false;
  const date = new Date(`${value}T00:00:00Z`);
  return !Number.isNaN(date.getTime()) && date.toISOString().slice(0, 10) === value;
}

function addOneDay(value: string): string {
  const date = new Date(`${value}T00:00:00Z`);
  date.setUTCDate(date.getUTCDate() + 1);
  return date.toISOString().slice(0, 10);
}

function validTime(value: string): boolean {
  const match = /^(\d{2}):(\d{2})(?::(\d{2}))?$/.exec(value);
  if (!match) return false;
  const hours = Number(match[1]);
  const minutes = Number(match[2]);
  const seconds = Number(match[3] ?? "0");
  return hours < 24 && minutes < 60 && seconds < 60;
}

function compactDate(value: string): string {
  return value.replaceAll("-", "");
}

function compactDateTime(date: string, time: string): string {
  const [hours, minutes, seconds = "00"] = time.split(":");
  return `${compactDate(date)}T${hours}${minutes}${seconds}`;
}

function escapeText(value: string): string {
  return value
    .replaceAll("\\", "\\\\")
    .replace(/\r\n|\r|\n/g, "\\n")
    .replaceAll(",", "\\,")
    .replaceAll(";", "\\;");
}

function foldLine(line: string): string {
  const encoder = new TextEncoder();
  let folded = "";
  let byteLength = 0;
  for (const character of line) {
    const characterLength = encoder.encode(character).length;
    if (byteLength + characterLength > 75) {
      folded += "\r\n ";
      byteLength = 1;
    }
    folded += character;
    byteLength += characterLength;
  }
  return folded;
}

function uid(identity: string): string {
  let first = 0x811c9dc5;
  let second = 0x9e3779b9;
  for (const byte of new TextEncoder().encode(identity)) {
    first = Math.imul(first ^ byte, 0x01000193);
    second = Math.imul(second ^ byte, 0x85ebca6b);
  }
  const hash = `${(first >>> 0).toString(16)}${(second >>> 0).toString(16)}`;
  return `${hash}@wilma-desktop.local`;
}

function timestamp(date: Date): string {
  return date.toISOString().replaceAll("-", "").replaceAll(":", "").replace(/\.\d{3}Z$/, "Z");
}

export function buildCalendarIcs(input: CalendarExportInput): string {
  const events: CalendarEvent[] = [];

  for (const lesson of input.lessons) {
    if (!validDate(lesson.date) || !validTime(lesson.start) || !validTime(lesson.end)) continue;
    const summary = lesson.groups
      .map((group) => group.full_caption || group.caption || group.short_caption)
      .filter(Boolean)
      .join(", ") || input.lessonFallback;
    const location = [...new Set(
      lesson.groups.flatMap((group) => group.rooms.map((room) => room.long_caption || room.caption)),
    )].filter(Boolean).join(", ");
    const teachers = [...new Set(
      lesson.groups.flatMap((group) =>
        group.teachers.map((teacher) => teacher.long_caption || teacher.caption),
      ),
    )].filter(Boolean).join(", ");
    const identity = [
      "lesson",
      lesson.date,
      lesson.start,
      lesson.end,
      lesson.reservation_id ?? "",
      lesson.schedule_id ?? "",
      summary,
      location,
      teachers,
    ].join("|");
    events.push({
      uid: uid(identity),
      start: compactDateTime(lesson.date, lesson.start),
      end: compactDateTime(lesson.date, lesson.end),
      allDay: false,
      summary,
      description: teachers || undefined,
      location: location || undefined,
    });
  }

  for (const exam of input.exams) {
    if (!validDate(exam.date)) continue;
    const subject = exam.subject || exam.course || exam.name || input.examLabel;
    const details = [exam.info, exam.name !== subject ? exam.name : null].filter(Boolean).join("\n");
    const identity = ["exam", exam.id, exam.date, subject].join("|");
    events.push({
      uid: uid(identity),
      start: compactDate(exam.date),
      end: compactDate(addOneDay(exam.date)),
      allDay: true,
      summary: `${input.examLabel}: ${subject}`,
      description: details || undefined,
    });
  }

  for (const assignment of input.homework) {
    if (!validDate(assignment.date)) continue;
    const subject = assignment.subject || assignment.course || input.homeworkLabel;
    const identity = [
      "homework",
      assignment.date,
      assignment.course,
      assignment.group_id ?? "",
      assignment.row,
      assignment.text,
    ].join("|");
    events.push({
      uid: uid(identity),
      start: compactDate(assignment.date),
      end: compactDate(addOneDay(assignment.date)),
      allDay: true,
      summary: `${input.homeworkLabel}: ${subject}`,
      description: assignment.text || undefined,
    });
  }

  const stamp = timestamp(input.now ?? new Date());
  const lines = [
    "BEGIN:VCALENDAR",
    "VERSION:2.0",
    "PRODID:-//Wilma Desktop//Calendar Export//EN",
    "CALSCALE:GREGORIAN",
    "METHOD:PUBLISH",
    "X-WR-CALNAME:Wilma Desktop",
    ...events.flatMap((event) => [
      "BEGIN:VEVENT",
      `UID:${event.uid}`,
      `DTSTAMP:${stamp}`,
      event.allDay
        ? `DTSTART;VALUE=DATE:${event.start}`
        : `DTSTART:${event.start}`,
      event.allDay
        ? `DTEND;VALUE=DATE:${event.end}`
        : `DTEND:${event.end}`,
      `SUMMARY:${escapeText(event.summary)}`,
      ...(event.description ? [`DESCRIPTION:${escapeText(event.description)}`] : []),
      ...(event.location ? [`LOCATION:${escapeText(event.location)}`] : []),
      "END:VEVENT",
    ]),
    "END:VCALENDAR",
  ];

  return `${lines.map(foldLine).join("\r\n")}\r\n`;
}
