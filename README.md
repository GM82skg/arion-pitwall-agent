# ARION Pit Wall — driver app

Sends your Le Mans Ultimate telemetry live to the ARION pit wall, so coaches can follow your car.
Windows only. Needs Le Mans Ultimate 1.2 or newer.

## How to use it
1. In the ARION crew app: **Profile → Telemetry key → Make key → Copy.**
2. Download `ARION-Pit-Wall-vX.Y.Z.exe` from **Releases** and run it.
   Windows may warn that the app is from an unknown publisher: **More info → Run anyway.**
3. Paste the key with **Paste** (or Ctrl+V and **Save**). Done — from now on it just runs.

**Streaming with OBS:** open **My dashboard**, click the chain icon at the top right of a panel, choose the background (0 % = see-through) and **Copy link**, then add it in OBS as a **Browser Source**. It shows that one panel.

**Updates:** the app checks for a newer version every 6 hours and shows **Update available**. **Update now** is only offered between sessions (Le Mans Ultimate closed, no coach watching): it downloads the new version, checks it against its SHA-256 and restarts. It never updates on its own.
To check right away: right-click the tray icon → **Check for updates**. The window opens and says whether you have the
latest version (or shows **Update available**).

### If Chrome or Windows warns
The app is new and not yet signed with a paid certificate, so Chrome and Windows don't know it yet and warn about
*every* program like that. The warning is about reputation, not about anything found in the file.
- **Chrome blocks the download:** open the downloads list (**Ctrl+J**) and choose to keep the file.
- **"Windows protected your PC":** **More info → Run anyway.**
- **To check the file yourself:** each release shows a SHA-256 code; paste it into virustotal.com → Search to see
  the results of about 70 antivirus scanners for exactly this file. The full source code is in this repository.
Download it only from this repository's **Releases** page.

The window shows: connected to ARION (and your car), Le Mans Ultimate on track, how many coaches watch.
Closing the window keeps it running in the tray. Left-click the tray icon to open the window again; right-click it for
**Show**, **Check for updates** and **Quit** (Quit stops sending).
Tick **Start with Windows** if you want it ready every time.

**Open my dashboard** shows your own car on this PC (map, inputs, tyres, traffic) in your browser — for example on a
second monitor. It works only on this PC, needs no login, and doesn't use one of the coaches' places.

**Save test report** writes a text file to your Desktop with measurements for the team (no personal data).

## Privacy
- The key stays on your PC, encrypted with your Windows account. The ARION database keeps only a scrambled
  (hashed) copy, so nobody can read your key there.
- The app sends telemetry only to coaches with pit wall access, directly from your PC to theirs (WebRTC).
- Your laps, and the best lap of each other car in your class, are saved on your own PC for lap comparisons
  (folder `ARION Pit Wall\laps` in your AppData). They are not uploaded by this version. Since v0.1.30 lap folders
  older than 30 days are deleted automatically, and the folder is kept under 2 GB (the oldest sessions go first; the
  current one is never deleted). About 260 KB per lap.
- Since v0.1.29 each session also has a small log on your PC (folder `ARION Pit Wall\sessions` in your AppData):
  your car's laps, stops, penalties, settings changes and the flags in full, plus the latest 10 laps of every other car.
  When a dashboard is reloaded, or a coach opens it later, it gets the session so far from this log, so Events and the
  laps table are still there. A new track, session type, server or car, or a session restart, starts a new log.
  About 0.2 MB for a 24-hour race; logs older than 30 days are deleted automatically. Not uploaded anywhere.
- Since v0.1.36 the app keeps the map of each track you drive (folder `ARION Pit Wall\tracks` in your AppData): the
  outline of your first clean lap there, a point every 5 m, and where its sector lines are. Every dashboard then shows the
  whole track from the start of a session. A few tens of KB per track; not uploaded anywhere. `flags.log` in the same
  folder notes each local yellow with the cars that were slow at that moment (car number, distance, speed, sector; no
  names), at most 1 MB, to confirm which of LMU's flag values belongs to which sector.
- `penalties.log` in the app's folder keeps LMU's own penalty, incident and track-limits lines as the game writes them
  (drivers' names as shown in the game; since v0.1.35 also incidents and track limits), at most 1 MB, so their format can
  be checked. Not uploaded anywhere.
- No SteamID, no IP address, no game files are stored by ARION. As with any direct connection, your PC and the
  coach's PC see each other's internet address while connected.

---

# ARION Pit Wall — εφαρμογή οδηγού

Στέλνει ζωντανά την τηλεμετρία σου από το Le Mans Ultimate στο pit wall της ARION, ώστε οι προπονητές να
βλέπουν το αυτοκίνητό σου. Μόνο για Windows, Le Mans Ultimate 1.2 ή νεότερο.

## Πώς τη χρησιμοποιείς
1. Στην εφαρμογή της ARION: **Προφίλ → Κλειδί τηλεμετρίας → Δημιουργία κλειδιού → Αντιγραφή.**
2. Κατέβασε το `ARION-Pit-Wall-vX.Y.Z.exe` από τα **Releases** και άνοιξέ το.
   Αν τα Windows προειδοποιήσουν για άγνωστο εκδότη: **Περισσότερες πληροφορίες → Εκτέλεση οπωσδήποτε.**
3. Πάτα **Επικόλληση** (ή Ctrl+V και **Αποθήκευση**). Τέλος — από εκεί και πέρα τρέχει μόνη της.

**Για streaming με OBS:** άνοιξε το **My dashboard**, πάτα το εικονίδιο αλυσίδας πάνω δεξιά σε ένα πάνελ, διάλεξε το φόντο (0 % = διάφανο) και **Copy link**, και πρόσθεσέ το στο OBS ως **Browser Source**. Δείχνει μόνο εκείνο το πάνελ.

**Ενημερώσεις:** η εφαρμογή ελέγχει για νέα έκδοση κάθε 6 ώρες και δείχνει **Διαθέσιμη ενημέρωση**. Το **Ενημέρωση τώρα** εμφανίζεται μόνο ανάμεσα σε συνεδρίες (κλειστό Le Mans Ultimate, κανένας προπονητής): κατεβάζει τη νέα έκδοση, την ελέγχει με το SHA-256 της και επανεκκινεί. Δεν ενημερώνεται ποτέ μόνη της.
Για έλεγχο αμέσως: δεξί κλικ στο εικονίδιο του tray → **Έλεγχος για ενημερώσεις**. Ανοίγει το παράθυρο και λέει αν έχεις
την πιο πρόσφατη έκδοση (ή δείχνει **Διαθέσιμη ενημέρωση**).

### Αν το Chrome ή τα Windows δείξουν προειδοποίηση
Η εφαρμογή είναι καινούργια και δεν έχει ακόμα πληρωμένη ψηφιακή υπογραφή, οπότε το Chrome και τα Windows δεν την
«γνωρίζουν» και προειδοποιούν για *κάθε* τέτοιο πρόγραμμα. Η προειδοποίηση αφορά τη φήμη του αρχείου, όχι κάτι που
βρέθηκε μέσα του.
- **Το Chrome μπλοκάρει τη λήψη:** άνοιξε τις λήψεις (**Ctrl+J**) και επίλεξε να κρατήσεις το αρχείο.
- **«Τα Windows προστάτευσαν τον υπολογιστή σας»:** **Περισσότερες πληροφορίες → Εκτέλεση οπωσδήποτε.**
- **Για να το ελέγξεις μόνος σου:** κάθε έκδοση δείχνει έναν κωδικό SHA-256· επικόλλησέ τον στο virustotal.com →
  Search για να δεις τα αποτελέσματα ~70 antivirus για ακριβώς αυτό το αρχείο. Ο πλήρης κώδικας είναι σε αυτό το repository.
Κατέβαζέ την μόνο από τη σελίδα **Releases** αυτού του repository.

Το παράθυρο δείχνει: σύνδεση με την ARION (και το αυτοκίνητό σου), αν το Le Mans Ultimate είναι στην πίστα,
πόσοι προπονητές βλέπουν. Το κλείσιμο του παραθύρου την αφήνει να τρέχει στο tray. Αριστερό κλικ στο εικονίδιο
του tray ξανανοίγει το παράθυρο· δεξί κλικ δίνει **Εμφάνιση**, **Έλεγχος για ενημερώσεις** και **Έξοδος** (η Έξοδος
σταματά την αποστολή). Τσέκαρε **Εκκίνηση με τα Windows** αν τη θέλεις έτοιμη κάθε φορά.

Το κλειδί μένει στον υπολογιστή σου, κρυπτογραφημένο με τον λογαριασμό σου στα Windows· η βάση της ARION κρατά μόνο
μια ανακατεμένη (hash) μορφή του. Η τηλεμετρία πηγαίνει απευθείας από τον υπολογιστή σου στους προπονητές με
πρόσβαση στο pit wall (WebRTC)· όσο είναι συνδεδεμένοι, οι δύο υπολογιστές βλέπουν ο ένας τη διεύθυνση internet
του άλλου, όπως σε κάθε απευθείας σύνδεση. Οι γύροι σου, και ο καλύτερος γύρος κάθε άλλου αυτοκινήτου της κατηγορίας σου, αποθηκεύονται στον υπολογιστή σου για
συγκρίσεις (φάκελος `ARION Pit Wall\laps` στο AppData)· αυτή η έκδοση δεν τους ανεβάζει πουθενά. Από την 0.1.30 οι φάκελοι γύρων παλαιότεροι από 30 ημέρες σβήνονται αυτόματα και ο φάκελος μένει κάτω από 2 GB (πρώτα φεύγουν οι παλαιότερες συνεδρίες· η τρέχουσα δεν σβήνεται ποτέ). Περίπου 260 KB ανά γύρο. Η ARION δεν αποθηκεύει SteamID, διεύθυνση IP ή αρχεία του παιχνιδιού.
Από την v0.1.29 κάθε session έχει και ένα μικρό αρχείο καταγραφής στον υπολογιστή σου (φάκελος `ARION Pit Wall\sessions`
στο AppData): οι γύροι, τα pit stops, οι ποινές, οι αλλαγές ρυθμίσεων του αυτοκινήτου σου και οι σημαίες ολόκληρα, και οι
τελευταίοι 10 γύροι κάθε άλλου αυτοκινήτου. Όταν το dashboard ανανεωθεί ή ένας προπονητής το ανοίξει αργότερα, παίρνει από
εκεί το session ως τώρα, οπότε τα Events και ο πίνακας γύρων δεν χάνονται. Άλλη πίστα, άλλο είδος session, άλλος server ή
άλλο αυτοκίνητο, ή restart του session, ξεκινούν νέο αρχείο. Περίπου 0,2 MB για αγώνα 24 ωρών· όσα είναι παλαιότερα από 30
ημέρες σβήνονται αυτόματα. Δεν ανεβαίνουν πουθενά.
Από την v0.1.36 η εφαρμογή κρατά τον χάρτη κάθε πίστας που οδηγείς (φάκελος `ARION Pit Wall\tracks` στο AppData): το
περίγραμμα του πρώτου καθαρού γύρου σου εκεί, ένα σημείο ανά 5 μέτρα, και πού είναι οι γραμμές των τομέων. Έτσι κάθε
dashboard δείχνει όλη την πίστα από την αρχή του session. Λίγες δεκάδες KB ανά πίστα· δεν ανεβαίνει πουθενά. Το
`flags.log` στον ίδιο φάκελο σημειώνει κάθε τοπική κίτρινη σημαία με τα αυτοκίνητα που ήταν αργά εκείνη τη στιγμή (αριθμός
αυτοκινήτου, απόσταση, ταχύτητα, τομέας· χωρίς ονόματα), έως 1 MB, για να επιβεβαιωθεί ποια τιμή σημαίας του LMU αντιστοιχεί
σε ποιον τομέα.
Το `penalties.log` στον φάκελο της εφαρμογής κρατά τις γραμμές του LMU για ποινές, incidents και track limits όπως τις
γράφει το παιχνίδι (ονόματα οδηγών όπως φαίνονται στο παιχνίδι· incidents και track limits από την v0.1.35), έως 1 MB,
ώστε να ελέγχεται η μορφή τους. Δεν ανεβαίνει πουθενά.

**Άνοιγμα του dashboard μου**: δείχνει το δικό σου αυτοκίνητο σε αυτόν τον υπολογιστή (χάρτης, πεντάλ, ελαστικά,
κίνηση) στον browser — π.χ. σε δεύτερη οθόνη. Λειτουργεί μόνο σε αυτόν τον υπολογιστή, χωρίς σύνδεση λογαριασμού, και
δεν πιάνει θέση προπονητή.

**Αποθήκευση αναφοράς δοκιμής**: γράφει ένα αρχείο κειμένου στην Επιφάνεια εργασίας με μετρήσεις για την
ομάδα (χωρίς προσωπικά στοιχεία).

---

## For developers
- `cargo test`: LMU's memory layout checked field by field, the protocol, the fake source, penalties, the track map
  recorder and the flags log, updates, report.
- `tests/e2e/*.py`: the app ⇄ a stand-in database (`mock_db.py`) ⇄ headless Chrome coaches and the dashboard, plus
  `update_e2e.py` against a stand-in for GitHub, and layout audits (`overlap_audit.py`, `fit_audit.py`).
- Command line (tests and demos): `--key arion_tk_… --fake` streams a fake car (`--fake-speed 10`, `--fake-penalties`,
  `--fake-settings`; with `--fake-penalties` car 8 also stops for 15 s every 6 minutes under a local yellow); `--update` and `--check-updates` do what the window's «Update now» and the tray's «Check for
  updates» do.
- `PROTOCOL.md`: exactly what is sent (since v0.1.36 the track map `track`; since v0.1.35 brake migration, anti-roll bars, regen, hybrid and engine values,
  inner-layer tyre temperatures, track limits, time scale, and per car finish status, qualifying position, incidents and
  track-limit points; session catch-up `hist` since v0.1.29; car frame with acceleration since v0.1.28; TC1/TC2/TC3 since v0.1.27).
  `THIRD-PARTY.md`: third-party notices. `assets/dashboard.html` is the pit wall dashboard built in for «My dashboard» (v0.1.36 carries dashboard v0.1.33).
- Releases: push a tag `vX.Y.Z`; GitHub builds, tests and publishes the exe with its SHA-256.

## Licensing & project status
Copyright (C) 2026 George Makridis (GM82)

Since 30 November 2026 (crew app v0.9.76, pit wall dashboard v0.1.27, driver app v0.1.30, website), ARION is
source-available under the [PolyForm Noncommercial License 1.0.0](./LICENSE): free for personal use, hobby projects and
other noncommercial purposes; any commercial use needs written permission from George Makridis. It comes WITHOUT ANY
WARRANTY (see «No Liability» in the licence).

**Development.** ARION was developed from scratch by George Makridis (GM82) for the ARION sim racing team. It is not a
fork of any other project, and apart from the open-source libraries and fonts named below it contains no code from
other projects.

**No GPL code.** The driver app uses open-source libraries under permissive licences (MIT, Apache-2.0 and similar) and,
for a few, the file-level MPL-2.0; all are listed with their notices in [THIRD-PARTY.md](./THIRD-PARTY.md). None is used under the GPL (checked 30 November 2026).

**TinyPedal as the reference.** Since v0.1.35, how LMU's data is read follows TinyPedal
(https://github.com/TinyPedal/TinyPedal, GPL v3): what LMU's fields mean, LMU's quirks, and readings such as brake
migration as a % and the incident and track-limits lines of LMU's results stream, and (v0.1.36) the track map from one
clean lap and the «slow car under a yellow» rule. These are facts about the game's
data; ARION's code is its own, and no TinyPedal code is copied into it.

**Earlier licences.** Release v0.1.29 was published under the GNU GPL v3 or later and releases up to v0.1.28 under
the MIT License; those licences still apply to those copies. The code has only ever had one contributor: no external pull
requests or contributions were merged, so nothing had to be removed or rewritten.

**Car makers' logos.** The built-in dashboard (from v0.1.33) shows car makers' logos from Simple Icons (CC0 1.0) and the
vehiclespecs.io brand-logos collection; each logo is its owner's trademark, used only to name the car's make. ARION has no
connection with these companies.

**Names and content.** The ARION name, logo and wordmark (`assets/arion.ico`, `assets/icon64.rgba`, `assets/wordmark.rgba` and the wordmark in
`assets/dashboard.html`), and the team's content (texts, photos, liveries,
results), are not covered by the licence; they belong to the ARION team, all rights reserved, and may not be used
without its permission.

**Άδεια χρήσης και κατάσταση του έργου.** Από τις 30 Νοεμβρίου 2026 (crew app v0.9.76, pit wall dashboard v0.1.27,
εφαρμογή οδηγού v0.1.30, ιστοσελίδα) η ARION διατίθεται με ορατό κώδικα, με την άδεια PolyForm Noncommercial License
1.0.0: δωρεάν για προσωπική χρήση, χόμπι και άλλους μη εμπορικούς σκοπούς· κάθε εμπορική χρήση χρειάζεται γραπτή άδεια
από τον George Makridis. Διατίθεται ΧΩΡΙΣ ΚΑΜΙΑ ΕΓΓΥΗΣΗ. Δες το [LICENSE](./LICENSE). Η ARION γράφτηκε από την αρχή
από τον George Makridis (GM82) για την ομάδα ARION· δεν είναι fork άλλου έργου και, εκτός από τις βιβλιοθήκες ανοιχτού
κώδικα του [THIRD-PARTY.md](./THIRD-PARTY.md) (όλες με ελεύθερες άδειες όπως MIT και Apache-2.0), δεν περιέχει κώδικα
άλλων έργων. Καμία δεν χρησιμοποιείται με GPL. Η έκδοση 0.1.29 κυκλοφόρησε με GNU GPL v3 ή νεότερη και οι εκδόσεις έως
0.1.28 με MIT· αυτές οι άδειες ισχύουν ακόμη για εκείνα τα αντίγραφα. Ο κώδικας είχε πάντα έναν μόνο συντελεστή: δεν
έγινε δεκτή καμία εξωτερική συνεισφορά, οπότε δεν χρειάστηκε να αφαιρεθεί ή να ξαναγραφτεί τίποτα. Το όνομα, το
λογότυπο και το wordmark της ARION και το περιεχόμενο της ομάδας δεν καλύπτονται από την άδεια· ανήκουν στην ομάδα
ARION.
