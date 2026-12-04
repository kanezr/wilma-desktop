# Wilma Desktop

[English](#wilma-desktop) · [Suomeksi](#wilma-desktop-suomeksi)

Wilma Desktop is an unofficial Windows-first desktop shell for the real Wilma
website. Sign-in and Wilma features are provided by the school's Wilma server.
The app is not affiliated with or endorsed by Visma.

Use Wilma according to your school's rules. The first-run notice must be
acknowledged before using the shell.

## Download

The first public release, v0.1.0, is available. Download the latest Windows x64
NSIS installer from [GitHub Releases](https://github.com/kanezr/wilma-desktop/releases/latest).

## Privacy and account data

- The app does not collect, store, or log passwords or telemetry.
- Sign-in takes place on the Wilma website. The embedded webview manages its
  own session data in a separate local profile for each account.
- Account labels, school URLs, selected account, language, zoom, notification,
  quiet-hours, and minimize-to-tray settings are stored locally in the app's
  operating-system data directory.
- Removing an account removes its local webview profile and session data.
- The app contacts the Wilma server and identity providers used during sign-in.
  Links outside the supported Wilma and identity-provider hosts open in the
  system browser.
- In release builds, update checks contact the public GitHub Releases API on
  startup. An installer is downloaded only after you choose to install an
  available update.
- Wilma may log out other sessions when you sign in elsewhere. This is Wilma's
  own behavior, not an app setting.

## Development

Requirements: Node.js/npm, Rust with the MSVC toolchain, and the Microsoft
WebView2 runtime.

```powershell
npm install
npm run tauri dev
```

Add an account by searching the bundled school directory and selecting your
Wilma. The directory contains 475 unique school addresses and works offline;
it is updated with app releases. Adding arbitrary URLs is not supported.

### Development-only JSON capture

When running a development build, enable **Capture Wilma list JSON responses**
in the sidebar, then visit Wilma's normal list pages. The bridge only observes
Wilma-originated, same-origin GET JSON responses whose path contains
`index_json` (or whose query identifies that variant), plus the exact
`/messages/list` route. It does not make network requests or open messages.
Token routes, POST responses, and individual message routes are excluded.
Captures are saved under the displayed
`wilma-debug-captures/<account-id>/` folder in the app-local data directory,
with a small metadata sidecar for each raw JSON file. Responses containing
credential-like fields are skipped. The limit is 2 MiB per file and 100 files
per app run.
The sidebar also shows recent same-origin fetch/XHR request paths, methods,
status codes, and content types (without query strings or request/response
bodies) to help diagnose which Wilma requests are available. This metadata is
displayed locally and is not saved.

Raw Wilma data may include personal information. Keep captures local, inspect
and redact them before sharing. Capture is disabled by default and unavailable
in release builds.

The app caches metadata from successful same-origin GET requests to
`/messages/list` and polls that same list endpoint in each account's hidden
webview every 5–10 minutes with per-account jitter. Polls are serialized; they
pause while offline or after Wilma redirects to sign-in, and use exponential
backoff after errors. No message bodies or other Wilma tabs are fetched. The
parser stores only message ID, sender, subject, and timestamp; it ignores other
fields and leaves read status unknown when Wilma does not provide it. The first
cache sync establishes a baseline, so existing messages are not counted as new.
Each account has a separate SQLite database under `wilma-cache/messages/`;
**Delete cached messages** removes the active account's SQLite database and
sidecars. A later list request recreates the cache file. Removing an account
also deletes its cache database. The database is currently unencrypted.

The system tray provides Open, per-account sync status, Pause notifications, and
Quit. Closing the window minimizes it to the tray by default; this can be
changed in the sidebar or tray menu. Message notifications can be disabled
globally or per account, and optional quiet hours use local time. Message
notification text contains only the account label and a count; it never includes
message subjects, senders, or bodies. An expired session also triggers a
sign-in reminder, and the tray shows which account needs attention. The tray
badge counts messages detected since the Messages list was last opened. It is
not an unread count, since Wilma's list response does not provide a reliable
read flag.

Clicking a notification opens that account's Messages page when Windows reports
the tap; an expired session will be redirected by Wilma to its sign-in page.
Windows only reports taps while the toast is on screen, not after it moves to
Action Center. Windows notifications should be tested from an installed build.

## Build the Windows installer

Install NSIS and make sure `makensis.exe` is available on `PATH`, then run:

```powershell
npm run tauri build
```

The root `VERSION` file is the canonical app version. Tauri builds synchronize
it to the npm, Cargo, and Tauri manifests before packaging.
The installer is written under
`src-tauri/target/release/bundle/nsis/`.

## Automated tests and publishing updates

The GitHub Actions test workflow runs on every branch push. It checks version
metadata, Rust formatting, the frontend build, and Rust tests. The release
workflow runs separately when a `v*` tag matches `VERSION`.

No updater signing key or additional GitHub secret is needed; the standard
workflow token is sufficient. The app checks the public GitHub Releases API and
verifies a downloaded installer against the SHA-256 digest GitHub publishes
with the release asset before launching it. This detects download corruption,
but it is not a cryptographic publisher signature: the app trusts GitHub and
the repository's release permissions.

Update `VERSION` and push the changes to your branch. After the test workflow
passes, tag that commit with the matching version:

```powershell
$version = (Get-Content VERSION -Raw).Trim()
git tag "v$version"
git push origin "v$version"
```

The custom updater checks the latest GitHub release on startup. The user must
click **Install update** to verify and launch the NSIS installer. The installer
then completes its normal installation flow.

## Checks

```powershell
npm run build
npm run version:check
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
cargo test --manifest-path src-tauri/Cargo.toml
```

The shell's offline notice reflects the operating system's network status. It
does not check whether a particular Wilma server is responding.

## License and security

The project is licensed under [MPL-2.0](./LICENSE). For private vulnerability
reports, see [SECURITY.md](./SECURITY.md).

# Wilma Desktop (suomeksi)

Wilma Desktop on epävirallinen Windows-työpöytäsovellus, joka näyttää koulun
Wilma-verkkosivuston sovelluksen sisällä. Kirjautumisen ja Wilman ominaisuudet
tarjoaa koulun oma Wilma-palvelin. Sovellus ei ole Visman virallinen tuote eikä
Visman hyväksymä tai tukema.

Käytä Wilmaa koulusi sääntöjen mukaisesti. Ensimmäisen käynnistyksen ilmoitus
on hyväksyttävä ennen sovelluksen käyttöä.

## Lataus

Ensimmäinen julkinen julkaisu v0.1.0 on saatavilla. Lataa uusin Windows x64
NSIS-asennuspaketti [GitHub Releases](https://github.com/kanezr/wilma-desktop/releases/latest) -sivulta.

## Tietosuoja ja tilitiedot

- Sovellus ei kerää, tallenna eikä kirjaa salasanoja tai telemetriatietoja.
- Kirjautuminen tapahtuu Wilma-verkkosivustolla. Jokaisella tilillä on oma
  paikallinen verkkonäkymäprofiili ja istuntotiedot.
- Tilien nimet, kouluosoitteet, valittu tili, kieli-, zoomaus-, ilmoitus-,
  hiljaisten tuntien ja ilmaisinalueen asetukset tallennetaan paikallisesti.
- Tilin poistaminen poistaa sen verkkonäkymäprofiilin ja istuntotiedot.
- Sovellus ottaa yhteyttä Wilma-palvelimeen ja kirjautumisessa käytettyihin
  identiteetintarjoajiin. Muut kuin tuetut Wilma- ja kirjautumislinkit avautuvat
  oletusselaimessa.
- Julkaisuversio tarkistaa päivitykset julkisesta GitHub Releases API:sta
  käynnistyksen yhteydessä. Asennuspaketti ladataan vasta, kun valitset
  saatavilla olevan päivityksen asentamisen.
- Wilma voi kirjata muita istuntoja ulos, kun kirjaudut sisään muualla. Tämä on
  Wilman omaa toimintaa.

## Kehitys

Vaatimukset: Node.js/npm, Rust MSVC-työkaluketjulla ja Microsoftin
WebView2-ajoympäristö.

```powershell
npm install
npm run tauri dev
```

Lisää tili etsimällä ja valitsemalla koulu sovelluksen mukana toimitettavasta
luettelosta. Luettelossa on 475 yksilöllistä kouluosoitetta, ja se toimii
ilman verkkoyhteyttä. Luettelo päivittyy sovellusjulkaisujen yhteydessä.
Muiden osoitteiden lisääminen ei ole tuettua.

### Kehittäjän JSON-tallennus

Kehitysversiossa voit ottaa sivupalkista käyttöön **Tallenna Wilman listojen
JSON-vastaukset** ja avata sitten Wilman tavallisia listanäkymiä. Silta seuraa
vain Wilman tekemiä saman alkuperän GET JSON -vastauksia, joiden polussa tai
kyselyssä on `index_json`, sekä tarkkaa `/messages/list`-reittiä. Se ei tee
verkkopyyntöjä eikä avaa viestejä. Token-reitit, POST-vastaukset ja yksittäisten
viestien reitit ohitetaan.

Tallenteet tallennetaan paikalliseen
`wilma-debug-captures/<account-id>/`-kansioon. Tunnistetietoja muistuttavia
kenttiä sisältävät vastaukset ohitetaan. Tiedoston enimmäiskoko on 2 MiB ja
sovelluksen käynnistyskerran enimmäismäärä 100 tiedostoa. Sivupalkissa näkyvät
myös viimeisimpien saman alkuperän fetch/XHR-pyyntöjen polut, menetelmät,
tilakoodit ja sisältötyypit. Pyyntömetatietoja ei tallenneta.

Wilman raakadata voi sisältää henkilötietoja. Säilytä tallenteet paikallisesti
ja anonymisoi ne ennen jakamista. Tallennus on oletusarvoisesti pois käytöstä
eikä ole käytettävissä julkaisuversiossa.

## Viestivälimuisti ja ilmaisinalue

Sovellus tallentaa onnistuneiden saman alkuperän GET `/messages/list` -pyyntöjen
metatiedot. Se pollaa listaa kunkin tilin piilotetussa verkkonäkymässä 5–10
minuutin välein satunnaistetulla aikataululla. Pollaus on sarjallistettu,
keskeytyy verkkoyhteyden puuttuessa tai kirjautumisen vanhentuessa ja käyttää
virheissä kasvavaa viivettä. Viestien sisältöä tai muiden Wilma-välilehtien
tietoja ei haeta.

Välimuistiin tallennetaan vain viestin tunniste, lähettäjä, aihe ja aikaleima.
Lukutilaa ei päätellä, jos Wilma ei toimita sitä. Ensimmäinen synkronointi
asettaa vertailutason, joten vanhoja viestejä ei lasketa uusiksi. Jokaisella
tilillä on oma SQLite-tietokanta paikallisessa `wilma-cache/messages/`-kansiossa.
**Poista viestivälimuisti** poistaa aktiivisen tilin tietokannan ja sen
sivutiedostot. Tilin poistaminen poistaa myös tietokannan. Tietokanta ei ole
tällä hetkellä salattu.

Ilmaisinalueen valikossa voi avata sovelluksen, tarkistaa tilien synkronointitilan,
keskeyttää ilmoitukset tai lopettaa sovelluksen. Ikkunan sulkeminen pienentää
sovelluksen oletusarvoisesti ilmaisinalueelle; asetusta voi muuttaa sivupalkista
tai ilmaisinalueen valikosta. Viesti-ilmoitukset voi poistaa käytöstä kaikilta
tileiltä tai tilikohtaisesti, ja hiljaiset tunnit käyttävät paikallista aikaa.
Ilmoituksessa näkyvät vain tilin nimi ja viestimäärä, ei viestin aihetta,
lähettäjää tai sisältöä. Vanhentuneesta istunnosta ilmoitetaan erikseen.

Ilmaisinalueen merkki näyttää viestit, jotka havaittiin Viestit-listan
viimeisimmän avaamisen jälkeen. Se ei ole lukemattomien viestien määrä, sillä
Wilman listavastaus ei tarjoa luotettavaa lukutilaa. Ilmoituksen napsautus avaa
tilin Viestit-sivun, jos Windows välittää napsautuksen sovellukselle. Wilma
ohjaa vanhentuneen istunnon kirjautumissivulle. Windows välittää napsautuksen
vain ilmoituksen ollessa näkyvissä, ei sen siirryttyä Action Centeriin.

## Windows-asennuspaketin rakentaminen

Asenna NSIS ja varmista, että `makensis.exe` löytyy `PATH`-ympäristömuuttujasta.
Suorita sitten:

```powershell
npm run tauri build
```

Juuren `VERSION`-tiedosto on sovelluksen kanoninen versio. Tauri-koonti
synkronoi sen npm-, Cargo- ja Tauri-määrityksiin ennen paketointia.
Asennuspaketti luodaan kansioon
`src-tauri/target/release/bundle/nsis/`.

## Automaattiset testit ja päivitysten julkaisu

GitHub Actions -testityönkulku käynnistyy jokaisesta haaran pushista. Se
tarkistaa versiotiedot ja Rust-muotoilun, kokoaa käyttöliittymän ja suorittaa
Rust-testit. Julkaisutyönkulku käynnistyy erikseen, kun `v*`-tunniste vastaa
`VERSION`-tiedoston sisältöä.

Päivitys ei tarvitse allekirjoitusavainta eikä erillisiä GitHub Actions
-salaisuuksia; tavallinen työnkulkutunniste riittää. Sovellus tarkistaa
julkisen GitHub Releases API:n ja vertaa asennuspakettia GitHubin ilmoittamaan
SHA-256-tiivisteeseen ennen asennusohjelman käynnistämistä. Tämä havaitsee
latauksen vioittumisen, mutta ei ole julkaisijan kryptografinen allekirjoitus.
Sovellus luottaa GitHubiin ja repositorion julkaisuoikeuksiin.

Päivitä `VERSION`, tee commit ja puske muutokset haaralle. Kun testityönkulku
on onnistunut, luo vastaava tunniste testatulle commitille:

```powershell
$version = (Get-Content VERSION -Raw).Trim()
git tag "v$version"
git push origin "v$version"
```

Päivitystoiminto tarkistaa uusimman GitHub-julkaisun käynnistyksen yhteydessä.
Asennusohjelma ladataan ja käynnistetään vasta, kun valitset päivityksen
asentamisen.

## Tarkistukset

```powershell
npm run build
npm run version:check
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
cargo test --manifest-path src-tauri/Cargo.toml
```

Kuoren offline-ilmoitus kertoo käyttöjärjestelmän verkkotilasta. Se ei tarkista,
vastaako jokin tietty Wilma-palvelin.

## Lisenssi ja tietoturva

Projektin lisenssi on [MPL-2.0](./LICENSE). Katso haavoittuvuuksien yksityistä
ilmoittamista koskevat ohjeet tiedostosta [SECURITY.md](./SECURITY.md).