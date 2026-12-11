import assert from "node:assert/strict";
import test from "node:test";
import { buildCalendarIcs } from "../src/lib/calendarExport.ts";

const fixedNow = new Date("2026-12-11T12:34:56.000Z");

test("exports lessons with local times and homework and exams as all-day events", () => {
  const calendar = buildCalendarIcs({
    lessons: [{
      date: "2026-12-14",
      start: "09:15",
      end: "10:00",
      reservation_id: 1,
      schedule_id: 2,
      groups: [{
        id: 3,
        course_id: null,
        short_caption: "Math",
        caption: "Math",
        full_caption: "Advanced Math",
        class_name: null,
        teachers: [{ caption: "Teacher", long_caption: "Teacher One" }],
        rooms: [{ caption: "419", long_caption: "Room 419" }],
      }],
      class_name: null,
      color: null,
    }],
    exams: [{
      id: 8,
      date: "2026-12-15",
      info: "Bring calculator",
      subject: "Math",
      course: "ma05",
      name: "Unit exam",
      grade: null,
      verbal_grade: null,
      seen: null,
      course_id: null,
      group_id: null,
      teachers: [],
    }],
    homework: [{
      date: "2026-12-16",
      text: "Pages 4–6",
      row: 1,
      group_id: null,
      subject: "Math",
      course: "ma05",
    }],
    lessonFallback: "Lesson",
    examLabel: "Exam",
    homeworkLabel: "Homework",
    now: fixedNow,
  });

  assert.match(calendar, /BEGIN:VCALENDAR\r\nVERSION:2\.0/);
  assert.match(calendar, /DTSTART:20261214T091500\r\nDTEND:20261214T100000/);
  assert.match(calendar, /SUMMARY:Advanced Math/);
  assert.match(calendar, /LOCATION:Room 419/);
  assert.match(calendar, /DTSTART;VALUE=DATE:20261215\r\nDTEND;VALUE=DATE:20261216/);
  assert.match(calendar, /SUMMARY:Exam: Math/);
  assert.match(calendar, /DESCRIPTION:Bring calculator\\nUnit exam/);
  assert.match(calendar, /SUMMARY:Homework: Math/);
  assert.match(calendar, /DTSTART;VALUE=DATE:20261216\r\nDTEND;VALUE=DATE:20261217/);
  assert.match(calendar, /DTSTAMP:20261211T123456Z/);
  assert.ok(calendar.endsWith("END:VCALENDAR\r\n"));
});

test("escapes event text, folds long UTF-8 lines, and ignores invalid events", () => {
  const calendar = buildCalendarIcs({
    lessons: [],
    exams: [{
      id: 1,
      date: "not-a-date",
      info: null,
      subject: "Bad",
      course: "",
      name: "",
      grade: null,
      verbal_grade: null,
      seen: null,
      course_id: null,
      group_id: null,
      teachers: [],
    }],
    homework: [{
      date: "2026-12-16",
      text: "A, B; C\\D\n" + "Å".repeat(90),
      row: 1,
      group_id: null,
      subject: "Math",
      course: "ma05",
    }],
    lessonFallback: "Lesson",
    examLabel: "Exam",
    homeworkLabel: "Homework",
    now: fixedNow,
  });

  assert.equal((calendar.match(/BEGIN:VEVENT/g) ?? []).length, 1);
  assert.match(calendar, /DESCRIPTION:A\\, B\\; C\\\\D\\n/);
  assert.match(calendar, /\r\n /);
  for (const line of calendar.split("\r\n")) {
    assert.ok(new TextEncoder().encode(line).length <= 75);
  }
});
