# Changelog

Notable changes to Wilma Desktop are documented here.

## 1.5.0 - 2026-12-12

### Added
- Show today's remaining lessons, next-lesson countdown, and unread message
  count in the tray quick-look popup, with a custom Wilma-blue icon and unread
  badge.
- Replace the native Windows tray menu with a custom, localized Wilma popup
  containing account switching and notification controls.

## 1.4.0 - 2026-12-11

### Added
- Add a persistent “Never show again” choice to the message read-status
  confirmation, which appears before opening read and unread messages.
- Search cached messages, announcements, and homework from the home dashboard;
  select a result to open or jump to it.
- Export schedule lessons, exams, and homework deadlines to an `.ics` file for
  importing into Google Calendar or Outlook. This is a file export, not a live
  calendar subscription.

## 1.3.0 - 2026-12-09

### Added
- Add configurable absence warnings with per-course limits and user-selected
  absence mark types; counts follow the selected attendance date range.
- Add local-only stars and labels to messages. These annotations stay on this
  computer and do not modify Wilma.
- Add a Starred folder to quickly find starred messages across message folders.

### Fixed
- Opening Wilma Desktop again now brings the existing window to the front
  instead of starting another instance.

## 1.2.1 - 2026-12-07

### Added
- Optionally start Wilma Desktop when you sign in to Windows and keep it in the
  system tray so message notifications can arrive.

### Changed
- Use the mouse wheel or trackpad over the top navigation to scroll it
  sideways. The page scrolls normally elsewhere, and the navigation scrollbar
  stays hidden.

## 1.2.0 - 2026-12-07

### Added
- Account sign-out button
- Added Swedish

### Changed
- Accounts without saved sign-in details are removed from the account list when
  the app starts.

### Fixed
- Navigator not showing fully on all resolutions, now scrollable so you can see 
  all the buttons on the navigator.

## 1.1.0 - 2026-12-06

### Changed

- Replaced the native Windows title bar with custom minimize, maximize, and close
  controls.
- Made it easier to drag and resize the app window.
- Added safeguards to limit what webpages opened inside the app can do.
- Clarified the project's Mozilla Public License 2.0 (MPL-2.0) information and
  improved checks for licenses of included software.
- Improved how messages and announcements are turned into readable text.

### Fixed

- Prevented update downloads from being redirected to unexpected websites.
- Removed leftover update files when the app starts.
- Cleared saved attendance-viewing status when an account is removed.
- Corrected credits for software used in the app.

## 1.0.1 - 2026-12-05

### Added

- Automatic update checks at startup, enabled by default and configurable in
  Settings.

### Fixed

- Corrected course activity detection so courses with active dates are shown as
  active.
- Improved update installer discovery and standardized the Windows installer
  filename.

## 1.0.0 - 2026-12-05

### Added

- Initial public release of Wilma Desktop.
- Wilma account management with messages, schedule, attendance, courses, and
  other school information.
- Finnish and English interfaces, appearance settings, notifications, and
  system-tray controls.
- In-app update checking and a Windows installer.
