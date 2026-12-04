# Wilma Desktop

[Suomeksi alempana](#wilma-desktop-suomeksi)

Wilma Desktop is an unofficial Windows-first desktop shell for the real Wilma
website. Sign-in and Wilma features are provided by the school's Wilma server.
The app is not affiliated with or endorsed by Visma.

Use Wilma according to your school's rules. The first-run notice must be
acknowledged before using the shell.

## Privacy and account data

- The app does not collect, store, or log passwords or telemetry.
- Sign-in takes place on the Wilma website. The embedded webview manages its
  own session data in a separate local profile for each account.
- Account labels, school URLs, selected account, language, and zoom settings
  are stored locally in the app's operating-system data directory.
- Removing an account removes its local webview profile and session data.
- The app contacts the Wilma server and identity providers used during sign-in.
  Links outside the supported Wilma and identity-provider hosts open in the
  system browser.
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

## Build the Windows installer

Install NSIS and make sure `makensis.exe` is available on `PATH`, then run:

```powershell
npm run tauri build
```

The installer is written under
`src-tauri/target/release/bundle/nsis/`.

## Checks

```powershell
npm run build
cargo test --manifest-path src-tauri/Cargo.toml
```

The shell's offline notice reflects the operating system's network status. It
does not check whether a particular Wilma server is responding.

----------------------------------------------------------------

# Wilma Desktop (Suomeksi)

Wilma Desktop on epävirallinen, ensisijaisesti Windowsille suunniteltu työpöytäkuori oikealle Wilma-verkkosivustolle. Kirjautumisen ja Wilma-ominaisuudet tarjoaa koulun oma Wilma-palvelin. Sovellus ei ole Visman virallinen tuote eikä Visman hyväksymä tai tukema.

Käytä Wilmaa koulusi sääntöjen mukaisesti. Ensimmäisen käynnistyksen ilmoitus on hyväksyttävä ennen kuoren käyttöä.

## Tietosuoja ja tilitiedot

  - Sovellus ei kerää, tallenna tai kirjaa salasanoja eikä telemetriatietoja.
  - Kirjautuminen tapahtuu Wilma-verkkosivustolla. Upotettu verkkonäkymä hallinnoi omaa istuntodataansa erillisessä paikallisessa profiilissa kullekin tilille.
  - Tilien tunnisteet, kouluosoitteet, valittu tili, kieli ja zoomausasetukset tallennetaan paikallisesti sovelluksen käyttöjärjestelmän datakansioon.
  - Tilin poistaminen poistaa myös sen paikallisen verkkonäkymäprofiilin ja istuntotiedot.
  - Sovellus ottaa yhteyttä Wilma-palvelimeen sekä kirjautumisessa käytettyihin identiteetintarjoajiin. Tuetun Wilman ja identiteetintarjoajien ulkopuoliset linkit avautuvat järjestelmän oletusselaimeen.
  - Wilma voi kirjata muut istunnot ulos, kun kirjaudut sisään toisaalla. Tämä on Wilman oma toimintatapa, ei sovelluksen asetus.

## Kehitys

Vaatimukset: Node.js/npm, Rust MSVC-työkaluketjulla sekä Microsoft WebView2 -ajonaikainen ympäristö.
PowerShell

```powershell
npm install
npm run tauri dev
```

Lisää tili etsimällä koulu sovelluksen mukana toimitettavasta luettelosta ja valitsemalla sen Wilma. Luettelossa on 475 yksilöllistä kouluosoitetta, ja se toimii ilman verkkoyhteyttä. Luettelo päivittyy sovellusjulkaisujen yhteydessä. Muiden osoitteiden lisääminen ei ole tuettua.

## Windows-asennuspaketin rakentaminen

Asenna NSIS ja varmista, että `makensis.exe` on `PATH-ympäristömuuttujassa`, ja suorita sitten:

```powershell
npm run tauri build
```

Asennuspaketti luodaan kansioon `src-tauri/target/release/bundle/nsis/`.

## Tarkistukset

```powershell
npm run build
cargo test --manifest-path src-tauri/Cargo.toml
```

Kuoren offline-ilmoitus heijastaa käyttöjärjestelmän verkkotilaa. Se ei tarkista, vastaaiko jokin tietty Wilma-palvelin.