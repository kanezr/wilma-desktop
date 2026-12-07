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

## What you can do

- View messages, your schedule, attendance, homework, exams, grades,
  announcements, and courses.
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
Choose **Quit** from the tray menu to exit, or change **Minimize to tray on
close** in **Settings → Notifications & tray**.

The app checks for new messages periodically while you are signed in. You can
turn notifications off globally or for individual accounts, pause them, or set
quiet hours. Notification text shows the account name and message count, not
the message subject or contents. The tray count is for new messages detected
since you last opened Messages; it is not a guaranteed unread count.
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

---

# Wilma Desktop (suomeksi)

Wilma Desktop on epävirallinen Windows-sovellus Wilman koulutietojen
tarkasteluun. Visma ei ole tehnyt tai hyväksynyt sovellusta, eikä se ole
Visman virallinen tuote.

[Lataa Wilma Desktop](https://github.com/kanezr/wilma-desktop/releases/latest) ·
[Lähdekoodi](https://github.com/kanezr/wilma-pc) ·
[Ilmoita ongelmasta](https://github.com/kanezr/wilma-pc/issues)

> **Ennen kirjautumista:** Noudata koulusi sääntöjä. Kirjautuminen tässä
> sovelluksessa voi kirjata sinut ulos Wilmasta toisella laitteella. Viestin
> avaaminen voi merkitä sen luetuksi.

## Aloittaminen

1. Lataa ja suorita uusin Windows-asennusohjelma yllä olevalta Releases-sivulta.
   Asenna ohjelma vain, jos luotat latauslähteeseen.
2. Avaa Wilma Desktop ja lue ilmoitus.
3. Etsi ja valitse koulusi.
4. Anna Wilma-käyttäjätunnuksesi ja salasanasi. Voit nimetä tilin, jotta erotat
   sen muista tileistä.
5. Valitse pyydettäessä käytettävä Wilma-rooli tai oppilas.

Voit lisätä muita tilejä tilivalikosta. Koululuettelo sisältyy sovellukseen,
joten Wilman verkko-osoitetta ei tarvitse syöttää.

### Kirjautumistietojen muistaminen

Kun **Muista minut** on valittuna, sovellus tallentaa kirjautumistiedot Windowsin
Credential Manageriin, jotta tili voidaan palauttaa, kun sovellus avataan
seuraavan kerran. Kun valinta ei ole käytössä, kirjautumistiedot säilyvät vain
muistissa nykyisen istunnon ajan. Tili ja sen paikalliset tiedot poistetaan
sovelluksen seuraavalla käynnistyskerralla, joten se täytyy lisätä ja siihen
täytyy kirjautua uudelleen. Salasanaa ei tallenneta sovelluksen asetustiedostoihin
tai lokeihin.

Valitse tilivalikosta **Poista tili**, jos haluat poistaa tilin heti. Sovellus
pyytää vahvistamaan poiston ja poistaa sitten tilin tallennetut kirjautumistiedot,
välimuistissa olevat viestit ja asetukset tältä tietokoneelta. Tämä ei poista
Wilma-tiliäsi.

## Ominaisuudet

- Viestit, lukujärjestys, poissaolot, läksyt, kokeet, arvosanat, tiedotteet ja
  kurssit.
- Useiden Wilma-tilien lisääminen ja vaihtaminen.
- Suomen-, ruotsin- ja englanninkielinen käyttöliittymä sekä ulkoasun asetukset.
- Viesti-ilmoitukset, hiljaiset tunnit ja asetus, joka pitää sovelluksen
  ilmaisinalueella ikkunan sulkemisen jälkeen.
- Sovelluksen voi käynnistää valinnaisesti Windowsin kanssa ilmaisinalueelle,
  jotta viesti-ilmoitukset voivat saapua taustalla.
- Päivitysten automaattinen tarkistaminen käynnistyksen yhteydessä (oletuksena
  käytössä) tai manuaalinen tarkistaminen kohdassa **Asetukset → Päivitykset**.
  Automaattisen tarkistuksen voi poistaa käytöstä asetuksista.

Wilma Desktopia kehitetään edelleen, eivätkä kaikki koulut tai Wilman
ominaisuudet välttämättä ole tuettuja. Koulut, jotka vaativat Suomi.fi- tai
muuta kertakirjautumista (SSO), eivät tällä hetkellä toimi sovelluksessa.
Käytä tällöin koulusi Wilma-verkkosivua.

## Ilmoitukset ja ilmaisinalue

Ikkunan sulkeminen jättää Wilma Desktopin oletusarvoisesti käyntiin
ilmaisinalueelle. Lopeta sovellus valitsemalla ilmaisinalueen valikosta
**Lopeta**, tai muuta asetusta kohdassa **Asetukset → Ilmoitukset ja
ilmaisinalue**.

Sovellus tarkistaa uusia viestejä ajoittain, kun olet kirjautuneena sisään.
Voit poistaa ilmoitukset käytöstä kaikilta tileiltä tai yksittäiseltä tililtä,
keskeyttää ne tai asettaa hiljaiset tunnit. Ilmoituksessa näkyvät tilin nimi ja
viestimäärä, ei viestin aihe tai sisältö. Ilmaisinalueen laskuri näyttää uudet
viestit, jotka on havaittu Viestit-näkymän avaamisen jälkeen; se ei välttämättä
vastaa lukemattomien viestien määrää.
Ota taustakäynnistys käyttöön kohdassa **Asetukset → Ilmoitukset ja
ilmaisinalue** valitsemalla **Käynnistä Windowsin kanssa ilmaisinalueelle**.
Asetus on oletuksena poissa käytöstä. Pidä **Muista minut** valittuna tileillä,
joilta haluat ilmoituksia uusista viesteistä.

## Tietosuoja

- Wilma Desktopissa ei ole mainoksia tai analytiikkaa. Sovellus ottaa yhteyttä
  Wilmaan kirjautumista ja koulutietojen lataamista varten. Kun automaattinen
  päivitystarkistus on käytössä, sovellus ottaa yhteyttä GitHubiin
  käynnistyessään. Voit poistaa tarkistuksen käytöstä kohdassa
  **Asetukset → Päivitykset**. Myös manuaalinen tarkistus käyttää GitHubia.
- Jos päätät ladata viestiin etäkuvia tai avata ulkoisen linkin, laitteesi ottaa
  yhteyttä myös kyseiseen osoitteeseen.
- Tiliasetukset tallennetaan tälle tietokoneelle. **Muista minut** tallentaa
  kirjautumistiedot Windows Credential Manageriin. Muussa tapauksessa
  kirjautumistiedot säilyvät muistissa nykyisen istunnon ajan ja tilin
  paikalliset tiedot poistetaan sovelluksen seuraavalla käynnistyskerralla.
- Sovellus tallentaa viestilistojen tietoja ja paikallisen tulostettavan
  välimuistin avaamistasi viesteistä. Välimuistia ei ole salattu. Tilin
  poistaminen poistaa myös sen tallennetut kirjautumistiedot, viestivälimuistin,
  tiliasetukset ja ulkoasutiedostot tältä tietokoneelta.
- Päivityksiä ei asenneta automaattisesti. Sovellus lataa päivityksen vasta,
  kun valitset sen asentamisen.

Tietoturva-asioista ilmoittaminen: [SECURITY.md](./SECURITY.md). Älä liitä
ongelmailmoitukseen salasanoja, viestien sisältöjä tai muita Wilman
henkilökohtaisia tietoja.

## Kehittäminen

Tarvitset Node.js/npm:n, Rustin Windows MSVC -työkaluketjulla sekä Microsoft
Edge WebView2 -ajoympäristön. Suorita projektikansiossa:

```powershell
npm install
npm run tauri dev
```

Windows-asennusohjelman rakentamiseen tarvitaan lisäksi NSIS:

```powershell
npm run tauri build
```

Projektin lisenssi on [MPL-2.0](./LICENSE).
