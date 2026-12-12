# Wilma Desktop

Wilma Desktop is an unofficial Windows app for checking school information from
Wilma in a desktop-friendly layout. It is not made by, affiliated with, or
endorsed by Visma.

[Download Wilma Desktop](https://github.com/kanezr/wilma-desktop/releases/latest) ·
[View the source code](https://github.com/kanezr/wilma-desktop) ·
[Report a problem](https://github.com/kanezr/wilma-desktop/issues)

> **Before you sign in:** Follow your school's rules. Signing in here may sign
> you out of Wilma on another device. Opening a message can mark it as read.

## Get started

1. Download and run the latest Windows installer from the Releases page above.
   Only install it if you trust the download source.
2. Open Wilma Desktop and read the notice.
3. Search for and choose your school.
4. Enter your Wilma username and password. You can give the account a name to
   help tell it apart from other accounts.
5. If asked, choose the Wilma role or student you want to use.

You can add more accounts from the account menu. The school list is built into
the app, so you do not need to enter a Wilma web address.

### Remembering your sign-in

With **Remember me** turned on, the app saves your sign-in in Windows
Credential Manager so it can restore the account when you next open the app.
With it turned off, the sign-in stays in memory only for the current session.
The account and its local data are removed the next time you start the app, so
you will need to add it and sign in again. Passwords are not written to the
app's settings files or logs.

Choose **Delete account** from the account menu to remove an account right away.
The app asks you to confirm, then removes that account's saved sign-in, cached
messages, and account settings from this computer. This does not delete your
Wilma account.

## Calendar export

Choose **Export calendar** on the schedule page to save schedule entries,
exams, and homework deadlines from the school terms Wilma provides. Import the
`.ics` file into Google Calendar or Outlook. This is a one-time file export,
not a live subscription; export a new file to update your calendar later.

## What you can do

- View messages, your schedule, attendance, homework, exams, grades,
  announcements, and courses.
- Export the schedule, exams, and homework deadlines as an `.ics` calendar file
  for importing into Google Calendar or Outlook.
- Search cached messages, announcements, and homework below the home dashboard.
  Select a result to open the message or announcement, or jump to the homework.
- Add and switch between school accounts.
- Choose English, Finnish, or Swedish and adjust the app's appearance.
- Set message notifications, quiet hours, and whether closing the window keeps
  the app in the system tray.
- Optionally start Wilma Desktop with Windows and keep it in the system tray so
  message notifications can arrive.
- Check for updates automatically at startup (enabled by default) or manually
  in **Settings → Updates**. You can turn off startup checks there.

Wilma Desktop is still being developed, and not every school or Wilma feature
may be supported. Schools that require Suomi.fi or another single sign-on (SSO)
provider cannot currently be used to sign in through the app; use your school's
Wilma website instead.

## Notifications and the system tray

Closing the window keeps Wilma Desktop running in the system tray by default.
Click the Wilma tray icon to open a custom Wilma-styled quick-look popup with
today's remaining lessons, a countdown to the next lesson, and the active
account's unread message count. It also lets you switch accounts, pause
notifications, open Wilma, or quit. The timetable and unread count refresh every
few minutes. The Wilma-blue tray icon shows a badge for newly detected messages.
Change **Minimize to tray on close** in **Settings → Notifications & tray**.

The app checks for new messages periodically while you are signed in. You can
turn notifications off globally or for individual accounts, pause them, or set
quiet hours. Notification text shows the account name and message count, not
the message subject or contents. The tray count is for new messages detected
since you last opened Messages; it is not the same as the unread count shown in
the quick-look popup.
Enable **Start with Windows and open in the tray** in **Settings → Notifications
& tray** to let Wilma Desktop run in the background after you sign in. This is
off by default. Keep **Remember me** enabled on accounts you want checked for
new messages.

## Privacy

- Wilma Desktop has no ads or analytics. It contacts Wilma to sign in and load
  school information. When automatic update checks are enabled, it contacts
  GitHub at startup; you can disable this in **Settings → Updates**. Manual
  checks also contact GitHub.
- If you choose to load remote images in a message or open an external link,
  your device also contacts that destination.
- Account settings are stored on this computer. **Remember me** stores the
  sign-in in Windows Credential Manager. Without it, the sign-in stays in
  memory for the current session, and the account's local data is removed the
  next time the app starts.
- The app stores message-list details and locally caches the printable content
  of messages you open. This local message cache is not encrypted. Removing an
  account also removes its saved sign-in, message cache, account settings, and
  appearance files from this computer.
- Updates are never installed automatically. The app downloads an update only
  after you choose to install one.

For a security report, see [SECURITY.md](./SECURITY.md). When reporting a
problem, do not include passwords, message contents, or other personal Wilma
information.

## Run from source

For development, install Node.js/npm, Rust with the Windows MSVC build tools,
and the Microsoft Edge WebView2 Runtime. Then, from the project folder:

```powershell
npm install
npm run tauri dev
```

To build a Windows installer, install NSIS and run:

```powershell
npm run tauri build
```

The project is licensed under [MPL-2.0](./LICENSE).