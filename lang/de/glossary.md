# German glossary and style

`coldplate-ui.po` holds the German word for every term: search it before you choose a new one, and use
the same word everywhere. This page lists only style, words that English does not tell apart and words
that are ruled out. The [general rules](../../docs/07_translating.md) cover placeholders and spaces.

## Style

- **Address:** buttons, menus, check boxes, headings and labels address nobody. An action is an
  infinitive with its object first („Profil hinzufügen“), “I” is dropped („Coldplate beim Anmelden
  starten“). Instructions use the polite imperative with „Sie“, never „du“. Statements do without where
  German allows it.
- **Capitals** only for nouns, „Sie“ and the first word: „Profil beim Start laden“.
- **A fragment stays a fragment:** an error reason put after a colon starts small unless its first word is
  a noun, and has no full stop.
- **No English is left** except names, units, file formats, protocols and Firmware, Offset, Report, Flags,
  MQTT topic. Compounds with a name take a hyphen („Coldplate-Dienst“, „USB-ID“). No compound with
  „Aqua Computer“.
- **Units** stay, with their space („5 %“). Only `m` for minutes becomes `min`. The decimal point stays a
  point.
- **Quotation marks** are „…“, inside them ‚…‘, also for `\"` around a name.
- **Length:** choose the shorter of two equal words. Abbreviate only where a picture shows that the text does
  not fit, then with a full stop („Temp.“).
- **Page names** are quoted as the page is called in German.
- **Dates:** days Mo, Di, Mi, Do, Fr, Sa, So and months Jan, Feb, Mär, Apr, Mai, Jun, Jul, Aug, Sep, Okt, Nov,
  Dez without a full stop. `{0}, {1} {2}, {3} {4}` becomes `{0}, {2}. {1} {3}, {5}`, `{0} {1} {2}` becomes
  `{1}. {0} {2}`, `{0} AM`/`PM` becomes `{0} vorm.`/`nachm.`
- **Articles:** das OCTO, der QUADRO, die D5 NEXT, der LEAKSHIELD, der aquaero, der high flow NEXT, das farbwerk
  360, die aquastream, der AMPINEL, der poweradjust 3. A name in a place (`{0}`) takes none.

## One English word, several German ones

| English | German |
|---|---|
| controller | control loop: der Regler; with a target value: der Sollwertregler, on an aquaero der PID-Regler; the device: die Lüftersteuerung |
| output | connector: der Ausgang; a fan's value in %: die Leistung; result of a block: der Ausgang, the block itself „Ausgabe“ |
| power | share in %: die Leistung; in W: die Leistungsaufnahme |
| input | of a block: der Eingang; typed in: die Eingabe |
| preset | fan mode: die Leistungsvorgabe; of a setting: der Standardwert |
| report | USB: der Report; text of `probe` or the collector: der Bericht |
| fallback | power: die Ersatzleistung; value: der Ersatzwert; temperature: die Ersatztemperatur; its time: die Wartezeit |
| action | output action: die Ausgabeaktion |
| memory | the computer's: der Arbeitsspeicher; the block: Speicher, Dauerspeicher; shared: der gemeinsame Speicher |
| log | one of them, also a recording: die Aufzeichnung; Data Log section: der Datenlogger; event log: das Ereignisprotokoll |
| trigger | of an output action: der Auslöser; the block: Flankenerkennung |
| desktop | the environment: die Arbeitsumgebung; the screen: der Desktop |
| design, appearance, renderer | das Design; Erscheinungsbild; Darstellung |
| message | e-mail, MQTT, one log entry: die Nachricht; on screen: die Meldung |
| finish, edition | die Ausführung |
| remove, delete | from a list: entfernen; for good: löschen |
| put back, bring back, restore | a profile: zurückschreiben; settings and LED controllers: zurückholen; “Restore Previous”: „Vorherigen Stand wiederherstellen“, “Original”: „Ursprünglichen …“ |
| start again, restart | erneut starten; neu starten |
| stop, quit | beenden |
| wire, link | blocks: verbinden; an override to a value: verknüpfen |
| connected | verbunden; in reasons and `coldplatectl`: angeschlossen |
| grid | on a page: das Raster; lines of a chart: Gitterlinien |
| note | on a chart: die Notiz; “Note:” in `coldplatectl`: Hinweis: |
| sleep; standby | der Energiesparzustand („Bereitschaft“ and „Ruhezustand“ are its kinds); of the high flow NEXT: der Bereitschaftsbetrieb |
| profile | das Profil; „Geräteprofil“ where a global one could be meant |
| None | „Keine“, for a profile „Keines“ |
| left alone; leave the device alone | maintenance mode: ruhen; nicht auf das Gerät zugreifen |
| left out | skipped: ausgelassen; on import: weggelassen |
| act on, affect | the signal output acts: wirken auf, schalten; „sich auswirken auf“ only for “have (no) effect on” |
| delay | block: Ein-, Ausschaltverzögerung; release delay: die Abfallverzögerung |
| limiter; rate limit | Begrenzer; Anstiegsbegrenzer |
| desktop's title bar; page heading | Titelleiste der Arbeitsumgebung; Seitenüberschrift |

## Not these

| Term | German | Never |
|---|---|---|
| fan controller | die Lüftersteuerung | Lüfterregler |
| D reset time | Rückstellzeit D | Nachstellzeit, Vorhaltezeit |
| update | die Aktualisierung | Update |
| this computer | dieser Computer | PC, Rechner |
| edition | die Ausführung | Variante |
| flow sensor | der Durchflusssensor | Durchflussmesser |
| set power (aquaero 4) | die eingestellte Leistung | anything that sounds measured |
| settings folder | der Ordner der Einstellungen | Einstellungsordner |
| release page | die Versionsseite | Release-Seite |
| firmware version | die Firmware-Version; „unter {0}“ for below | Firmwareversion |
| the Windows software | die Windows-Software | any product name |
