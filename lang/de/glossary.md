# German glossary and style

Every recurring term of Coldplate has one German rendering here. Whoever
translates `coldplate-ui.po` into German uses these words and no others. So
the same thing has the same name on every page, in every message and in the
event log. A word not listed is translated freely, in the spirit of the
list.

The terms are the ones a German speaker who knows water cooling and control
technology expects. Where one English word means two things, the table says
which German word goes where. The entry's notes (`#.` lines) tell which one
is meant. Translations already in the catalogue follow the same rules and
are changed where they differ.

## Style

### How the user is addressed

| Text | Address | Example |
|---|---|---|
| Buttons, menu entries, check boxes, list choices, headings and labels | nobody. An action is an infinitive, the object first; a thing is a noun | „Speichern“, „Löschen“, „Profil hinzufügen“, „Beim Anmelden starten“; „Einstellungen“, „Drehzahl“ |
| Sentences that tell the reader to do something | the polite imperative with „Sie“. „Sie“, „Ihr“, „Ihnen“ are always capitalised. Never „du“ | „Drücken Sie +, um eine Aufzeichnung anzulegen.“ „Wählen Sie oben einen Wert, um seine letzten zehn Minuten zu sehen.“ |
| Statements | none where German allows it. Where the English says “you” and the sentence reads badly without it, „Sie“ | „Das Passwort wird einmal an den Dienst geschickt …“ |
| “I” in a check box | dropped | „Start Coldplate when I log in“ → „Coldplate beim Anmelden starten“ |

### Writing

- **Capitals as German writes them.** Nouns are capitalised everywhere. A
  heading, label or button starts with a capital like any sentence.
  Otherwise only nouns and „Sie“ are capitalised: „Profil beim Start
  laden“, not „Profil Beim Start Laden“.
- **A fragment stays a fragment.** Some texts are put after a colon by
  another text: most error reasons, as the notes say. They start with a
  small letter unless the first word is a noun. They end without a full
  stop, as the English does: „der Desktop hat nicht geantwortet“.
- **Punctuation at the end** follows the English: a full stop where it has
  one, none where it has none, „…“ where it has `…`.
- **No English is left**, except names, units and the words this glossary
  keeps on purpose (Firmware, Offset, Report, MQTT topic).
- **Names stay as they are:** Coldplate, OCTO, Aqua Computer, product and
  company names. So do names of programs and desktop parts (GNOME,
  AppIndicator, systemd, Flatpak, Slint, Noto Sans). Likewise file formats
  (CSV, XML, JSON), protocols (USB, MQTT, TLS, STARTTLS) and licence names.
  Compounds with a name take a hyphen: „Coldplate-Dienst“, „USB-ID“,
  „MQTT-Konto“, „E-Mail-Konto“.
- **Units stay as they are**: `rpm`, `°C`, `K`, `%`, `l/h`, `W`, `A`, `V`,
  `s`, `px`, `°`. The one exception: `m` for minutes (in `{3} m`) becomes
  `min`, as `m` is metres in German. The space between a number and its
  unit, `%` included, is kept as in the English („5 %“).
- **The decimal point stays a point**, in sentences too: „2.5 ergibt 2“.
  Coldplate writes and reads numbers with a point in every language.
- **Quotation marks** are „…“, and ‚…‘ inside them. English “…” and "…"
  become „…“. Where the Rust code writes `\"` around a name, the German has
  „…“ in the same place.
- **Places are kept exactly:** `{0}`, `{1}`, `{2}` … , `{}` and `{n}`, each
  as often as in the English. Numbered places (`{0}`, `{1}` …) may be
  reordered; `{}` takes the values in turn and cannot be. In a plural entry
  both forms keep `{n}`.
- **A doubled brace stays doubled** (`{{`, `}}`). Words in braces that the
  user types into a text (`{value}`, `{name}`) stay exactly as in the
  English.
- **Line breaks (`\n`) and leading or trailing spaces are kept**, double
  spaces too (`%  to`, `min {0}   max {1}`): they lay the text out.
- **Length.** German is longer than English. On buttons, column heads,
  block heads and short labels, choose the shorter of two equal words.
  Abbreviate only where a picture of the page shows the text does not fit,
  then with a full stop („Temp.“).
- **Plural entries:** `msgstr[0]` is the form for one, `msgstr[1]` for
  every other count, as in English.
- **Spelling** is today's standard German: „ß“ after a long vowel
  („Größe“), „Durchfluss“, „Schlüssel“.
- **Quoted page names** are written as the page is called in German, even
  where the English quotes it a little differently:

| English | German |
|---|---|
| the “Analyze data” page | „Analyse“ |
| the “Input Values” page | „Eingabewerte“ |
| the element offered as “Log data chart” | „Aufzeichnungsdiagramm“ |
| `Coldplate -> Accounts` | `Coldplate -> Konten` |

### Dates and times

| What | German |
|---|---|
| Day names | Montag, Dienstag, Mittwoch, Donnerstag, Freitag, Samstag, Sonntag |
| Shortened (the hotkey and rule days), without a full stop | Mo, Di, Mi, Do, Fr, Sa, So |
| Months | Januar … Dezember |
| Shortened (context “month, shortened”), without a full stop | Jan, Feb, Mär, Apr, Mai, Jun, Jul, Aug, Sep, Okt, Nov, Dez |
| A date with its time, on the 24-hour clock `{5}`: `{0}, {1} {2}, {3} {4}` | `{0}, {2}. {1} {3}, {5}` („Mittwoch, 25. November 2026, 15:04“) |
| Where room is short: `{0} {1} {2}` | `{1}. {0} {2}` („25. Nov 15:04“) |
| `{0} AM`, `{0} PM` (not shown when the date texts above use `{5}`, but translated all the same) | `{0} vorm.`, `{0} nachm.` |
| A stretch of time | keeps its dash: `{0} – {1}` |

## The device and its parts

| English | German | When |
|---|---|---|
| device | das Gerät | the OCTO or any other connected hardware |
| fan controller (kind of device; “OCTO fan controller”) | die Lüftersteuerung | the device as a whole. Never „Lüfterregler“: a *Regler* is the control loop below |
| RGB controller | die RGB-Steuerung | kind of device |
| flow sensor (kind of device) | der Durchflusssensor | |
| leak protection | der Leckschutz | kind of device |
| fan | der Lüfter | a fan, and the fan output named after it („Lüfter 3“) |
| pump | die Pumpe | |
| output (the connector a fan or pump is plugged into; “this output”, “signal output”) | der Ausgang | hardware connector. „Signalausgang“ |
| output, Output (a fan's value: how far it is driven, in %) | die Leistung | „Leistung 45 %“, „{0} Leistung“ |
| power (the share a fan is driven at, in %) | die Leistung | „Mindestleistung“, „Maximalleistung“, „Ausgangsleistung“ |
| power consumption (W) | die Leistungsaufnahme | „Gesamtleistungsaufnahme“ for “Total power” (it is in W) |
| current | der Strom | „Gesamtstrom“ |
| voltage | die Spannung | „Versorgungsspannung“ |
| speed, rotation speed (of a fan) | die Drehzahl | „Drehzahlsignal“, „Endwert der Drehzahlskala“ |
| sensor | der Sensor | |
| temperature sensor | der Temperatursensor | |
| software sensor | der Softwaresensor | a sensor of the device fed by the service with a value from the computer |
| flow | der Durchfluss | „Durchfluss in“, „Impulse pro Liter“ |
| pressure (coolant) | der Druck | LEAKSHIELD: „Druck“, „Solldruck“ |
| reservoir | der Ausgleichsbehälter | „Füllmenge des Ausgleichsbehälters“; on overview tiles „Füllmenge Behälter“, „Volumen Behälter“ |
| temperature | die Temperatur | |
| target temperature | die Solltemperatur | the value a target controller holds |
| startup temperature | die Starttemperatur | where a curve begins; “Start” on the curve: „Start“ |
| controller (the control loop that sets a fan's power) | der Regler | „Reglerausgang“, „Reglerquelle“, „Reglergeschwindigkeit“ |
| curve controller | der Kurvenregler | |
| controller with a target value (PID) | der Sollwertregler | |
| Factor P, I, D; D reset time | Faktor P, Faktor I, Faktor D; Rückstellzeit D | the letters stay. Never „Nachstellzeit“ or „Vorhaltezeit“: the reset time is neither the I nor the D time of a PID controller |
| controller speed: slowest (−2), slower (−1), normal speed, faster (+1), fastest (+2), user defined | Reglergeschwindigkeit: am langsamsten (−2), langsamer (−1), normale Geschwindigkeit, schneller (+1), am schnellsten (+2), benutzerdefiniert | |
| curve | die Kurve | |
| curve shape (of the automatic setup) | die Kurvenform | |
| minimum, maximum temperature (of the automatic setup) | die Mindesttemperatur, die Maximaltemperatur | like „Mindestleistung“, „Maximalleistung“ |
| power preset | die Leistungsvorgabe | the mode with a fixed power |
| hysteresis | die Hysterese | „Hysterese, K“ |
| start boost (“Full power until it turns”) | die Anlaufhilfe | „Volle Leistung bis zum Anlaufen“ |
| minimum power | die Mindestleistung | „Mindestleistung nie unterschreiten“ |
| maximum power | die Maximalleistung | |
| fallback power | die Ersatzleistung | what an output gets while its source has no value |
| fallback value, fallback time | der Ersatzwert, die Wartezeit bis zum Ersatzwert | the same idea for a data source block. The wait runs while the value is missing |
| override (offsets and scale on a controller) | die Übersteuerung | „Reglerübersteuerung“, „Übersteuerung zurücksetzen“ |
| input offset, output offset | der Eingangs-Offset, der Ausgangs-Offset | |
| output scale, output scale factor | der Ausgangsfaktor | both English wordings |
| offset (correction of a temperature sensor) | der Offset | |
| correction (of the flow sensor) | die Korrektur | |
| alarm; raised | der Alarm; ausgelöst | „Alarm ausgelöst“, „Alarm, wenn …“ |
| limit; lower limit, upper limit | der Grenzwert; unterer Grenzwert, oberer Grenzwert | |
| profile (one of the device's four) | das Profil | „Profil {0}“, „Geräteprofil“ when it must be told apart from a global profile |
| device settings | die Geräteeinstellungen | |
| backup (a file of the device's settings) | die Gerätesicherung | |
| firmware | die Firmware | „Firmware-Aktualisierung“ |
| update | die Aktualisierung | never „Update“ |
| factory defaults | die Werkseinstellungen | |
| serial number | die Seriennummer | |
| hardware (revision) | die Hardware | |
| report (USB: feature report, output report, settings report, names report, status report) | der Report | „Feature-Report“, „Einstellungs-Report“, „Namens-Report“, „Statusreport“: a technical term of USB, kept |
| report (what `coldplatectl probe` prints to send in) | der Bericht | |
| strips (LED) | die Streifen | „LED-Streifen“ where it would be unclear |
| brightness | die Helligkeit | |
| fan controller, pump controller (the control loop, as a chart source on the D5 NEXT display) | der Regler des Lüfters, der Regler der Pumpe | „Lüfterregler“ stays banned; the device is „die Lüftersteuerung“ |
| target flow | der Solldurchfluss | like „Solltemperatur“ and „Solldruck“ |
| go to its fallback (a fan, a curve) | auf seine, ihre Ersatzleistung wechseln | „erhält seine Ersatzleistung“ for “gets its fallback power” |
| flow alarm, coolant alarm, fan alarm; go off | der Durchflussalarm, der Kühlmittelalarm, der Lüfteralarm; ausgelöst werden | „Alarmgrenzwert des Durchflusses“, „Alarmgrenzwert des Kühlmittels“ |
| edition (of the aquastream: Advanced, Ultra) | die Ausführung | never „Variante“ |

## Automation

| English | German | When |
|---|---|---|
| automation | die Automatisierung | the name of that part of Coldplate. „in der Automatisierung“ |
| input value | der Eingabewert | a number set by hand; page „Eingabewerte“ |
| input (of a block, of a table row, A and B) | der Eingang | |
| input (where an override's values come from: typed in here) | die Eingabe | |
| output (the result of a block) | der Ausgang | |
| control (what sets an input value) | das Bedienelement | „Bedienelement hinzufügen“; on an overview page the element kind too |
| slider | der Schieberegler | |
| button (control) | die Schaltfläche | |
| control dial (a knob to turn) | der Drehregler | |
| numeric input; field (a control) | die Zahleneingabe; das Eingabefeld | |
| switch (control on a page, and the block that passes one of two inputs) | der Schalter | one entry for both |
| action (control without a face) | die Aktion | |
| absolute, relative, relative (loop), reset (what a press does) | absolut, relativ, relativ (umlaufend), zurücksetzen | |
| virtual sensor | der virtuelle Sensor | page „Virtuelle Sensoren“ |
| block | der Block | plural „Blöcke“ |
| graph (the blocks of one sensor or action, wired together) | der Graph | |
| wire (blocks together) | verbinden | |
| canvas | die Arbeitsfläche | where the blocks lie |
| output action | die Ausgabeaktion | page „Ausgabeaktionen“ |
| trigger (the input of an output action's graph; “the number at the trigger”) | der Auslöser | set off → auslösen |
| global profile | das globale Profil | page „Globale Profile“ |
| rule | die Regel | „Regel hinzufügen“, „Regeln“ |
| condition | die Bedingung | |
| hold (a rule or condition holds) | zutreffen | „Profil, wenn keine Regel zutrifft“ |
| priority | die Priorität | |
| hotkey | das Tastenkürzel | page „Tastenkürzel“ |
| key, key combination | die Taste, die Tastenkombination | |
| Alt, Shift, Ctrl, Super (Windows key) | Alt, Umschalt, Strg, Super (Windows-Taste) | |
| run (an output action, a command) | ausführen | a program „läuft“ |
| command, command line | der Befehl, die Befehlszeile | |
| process name | der Prozessname | |

Groups and kinds of block:

| English | German |
|---|---|
| Sources, Functions, Logic, Filters (groups) | Quellen, Funktionen, Logik, Filter |
| Data source | Datenquelle |
| In, Out (block heads; the other heads are formulas such as `X=lim(min,max)`, so these fit) | Eingang, Ausgang |
| Output (context graph: the block that takes the result) | Ausgabe |
| Constant, Comment, Random number, Process (the block: 1 while a program runs) | Konstante, Kommentar, Zufallszahl, Prozess |
| Addition, Subtraction, Multiplication, Division | Addition, Subtraktion, Multiplikation, Division |
| Power (A to the power of B), Square root, Logarithm | Potenz, Quadratwurzel, Logarithmus |
| Sine, Cosine, Tangent | Sinus, Kosinus, Tangens |
| Average, Minimum, Maximum, Peak | Mittelwert, Minimum, Maximum, Spitzenwert |
| Round; rounding Down, Nearest, Up | Runden; Abrunden, Runden, Aufrunden |
| Limiter, Table, Trend, Low pass filter | Begrenzer, Tabelle, Trend, Tiefpass |
| And, Or, Not | UND, ODER, NICHT |
| Equal, Not equal, Greater, Greater or equal, Less, Less or equal | Gleich, Ungleich, Größer, Größer oder gleich, Kleiner, Kleiner oder gleich |
| Memory, Lasting memory | Speicher, Dauerspeicher |
| Trigger (block: 1 for a second when the input rises) | Flankenerkennung |
| On delay, Off delay | Einschaltverzögerung, Ausschaltverzögerung |
| Counter, Ramp | Zähler, Rampe |
| Sine wave, Square wave, Triangle wave, Sawtooth wave | Sinusschwingung, Rechteckschwingung, Dreieckschwingung, Sägezahnschwingung |
| damping | Dämpfung |

Kinds of output action:

| English | German |
|---|---|
| None | Keine |
| Play a sound | Ton abspielen |
| Notification; Message that stays | Benachrichtigung; Bleibende Meldung |
| Event log | Ereignisprotokoll |
| Load a global profile | Globales Profil laden |
| Set or step an input value | Eingabewert setzen oder verstellen |
| Run a command | Befehl ausführen |
| Send an e-mail; Publish over MQTT | E-Mail senden; Über MQTT veröffentlichen |
| Shut down or suspend: Shut down, Restart, Suspend, Hibernate | Herunterfahren oder Bereitschaft: Herunterfahren, Neu starten, Bereitschaft, Ruhezustand |
| System log (the journal); Start a systemd unit; Unit (context systemd) | Systemprotokoll; systemd-Unit starten; Unit |
| Category: Information, Success, Warning, Error (of an output action, and the level of a line in a log) | Kategorie: Information, Erfolg, Warnung, Fehler |
| Display time | Anzeigedauer |

Kinds of condition, and the times of an interval:

| English | German |
|---|---|
| Compare, Program runs, Time of day, Interval | Vergleich, Programm läuft, Uhrzeit, Intervall |
| Total time, Starts after, Holds for; one round of it | Gesamtdauer, Beginnt nach, Dauert; die Runde |

## Data

| English | German | When |
|---|---|---|
| data log (one of them), log (noun) | die Aufzeichnung | „Aufzeichnung {0}“, „Diese Aufzeichnung leeren“ |
| Data Log (section of the navigation) | der Datenlogger | only as the name of that section |
| log (verb), logged | aufzeichnen, aufgezeichnet | |
| Log Settings (page) | Aufzeichnungseinstellungen | |
| event log | das Ereignisprotokoll | the lists of what the window, the service and the output actions did; „Alle drei Protokolle leeren“ for “Empty All Three Logs” there; „Jeden Lauf vermerken“ for “Note each run” of an output action |
| interval | das Intervall | |
| value | der Wert | |
| chart | das Diagramm | |
| saved chart, chart manager | das gespeicherte Diagramm, die Diagrammverwaltung | |
| Log chart (element) | das Aufzeichnungsdiagramm | |
| data series, data sources | die Datenreihe, die Datenquellen | |
| line across, line down; note (on a chart) | waagerechte Linie, senkrechte Linie; die Notiz | |
| stretch (of time, of the log) | der Zeitraum | |
| export (noun: a file written for other programs) | der Export | „Export {0}“, page „Exporte“ |
| export (verb), Export (switch) | exportieren, Exportieren | |
| import | importieren, der Import | |
| shared memory | der gemeinsame Speicher | “the computer's memory” in that sense: „Arbeitsspeicher“ |
| quick view | die Schnellansicht | |
| analysis, “Analyze data” | die Analyse | the page |
| highest, lowest, latest, average | Höchster, Niedrigster, Letzter, Mittelwert | column heads; „min {0}   max {1}   ø {2}“ keeps min, max, ø |

## The window

| English | German | When |
|---|---|---|
| window | das Fenster | |
| page; overview page | die Seite; die Übersichtsseite | „Seite {0}“ |
| element (on an overview page) | das Element | |
| kinds of element: Text, Number, Bar graph, Gauge, Ring gauge, Ring, Circle, Rectangle, Panel, Image, Drawing, Fan, Control, Saved chart, Log chart | Text, Zahl, Balkendiagramm, Zeigerinstrument, Ringanzeige, Ring, Kreis, Rechteck, Fläche, Bild, Zeichnung, Lüfter, Bedienelement, Gespeichertes Diagramm, Aufzeichnungsdiagramm | |
| dial (the face of a gauge), needle, scale | das Zifferblatt, der Zeiger, die Skala | |
| Drawing (context renderer: what draws the window) | Darstellung | |
| navigation; section of it | die Navigation; der Bereich | |
| tray, system tray; tray icon; tray menu | der Systemabschnitt; das Symbol im Systemabschnitt; das Menü im Systemabschnitt | |
| task bar; application menu | die Kontrollleiste; das Anwendungsmenü | |
| desktop (the desktop environment that takes hotkeys and shows icons) | die Arbeitsumgebung | „Die Arbeitsumgebung hat die Tastenkürzel übernommen.“ |
| desktop (the screen a page is put on); desktop page | der Desktop; die Desktopseite | „Coldplate-Desktopseite“ |
| design (the window light or dark); Follow the system (context design), Light, Dark; what the desktop prefers | das Design; Dem System folgen, Hell, Dunkel; was die Arbeitsumgebung bevorzugt | „bevorzugt die Arbeitsumgebung keines, gilt das helle Design“ |
| shortcut settings (of the desktop) | die Kurzbefehl-Einstellungen | |
| settings | die Einstellungen | |
| service; the Coldplate service | der Dienst; der Coldplate-Dienst | page „Dienst“, „Dienstverwaltung“ |
| maintenance mode | der Wartungsmodus | |
| application; start-up | die Anwendung; der Start | „Anwendungsstart“ |
| account; e-mail account; MQTT account | das Konto; das E-Mail-Konto; das MQTT-Konto | page „Konten“ |
| message (e-mail, MQTT) ; message (on screen) | die Nachricht ; die Meldung | |
| sender address, subject, user name, password, server, port | Absenderadresse, Betreff, Benutzername, Passwort, Server, Port | |
| MQTT topic | das MQTT-Topic | |
| protected (TLS), not protected | verschlüsselt (TLS), unverschlüsselt | „Verschlüsselt nach Absprache (STARTTLS)“ |
| this computer | dieser Computer | never „PC“ or „Rechner“ |
| hardware monitor, hardware monitoring | der Hardware-Monitor, die Hardware-Überwachung | |
| processor, graphics cards, drives, network, mainboard | Prozessor, Grafikkarten, Laufwerke, Netzwerk, Mainboard | |
| units; language; help | Einheiten; Sprache; Hilfe | |
| colour, finish (of the icon): copper, black, white | die Farbe, die Ausführung: Kupfer, Schwarz, Weiß | |
| file; picture; folder | die Datei; das Bild; der Ordner | |
| screenshot (a picture of the window) | das Bildschirmfoto | |
| licences | die Lizenzen | |
| Appearance (heading in the settings) | Erscheinungsbild | „Design“ and „Darstellung“ mean other things |
| Renderer (label on the Help page) | Darstellung | what draws the window |
| safe mode | der abgesicherte Modus | „Abgesicherten Modus beenden“ |
| pairing key; pairing string (Home Assistant) | der Kopplungsschlüssel; die Kopplungszeichenfolge | the string contains the key |
| user guide | das Benutzerhandbuch | |
| software centre | die Softwareverwaltung | the desktop's program for installing software |

## Verbs on buttons

A button is the infinitive with its object in front of it: „Profil
hinzufügen“, „Diese Regel entfernen“.

| English | German | When |
|---|---|---|
| add | hinzufügen | „Hinzufügen“, „Bedingung hinzufügen“ |
| make (a new thing), Press + to make one | anlegen | „Drücken Sie +, um eine anzulegen.“ |
| remove | entfernen | takes something out of a list, a row, a colour, a condition |
| delete | löschen | removes for good: a page, a profile, data |
| save | speichern | |
| load | laden | |
| apply | übernehmen | „Übersteuerung übernehmen“ |
| keep (“Keep It”, keep the value) | beibehalten | „Beibehalten“ |
| choose, pick | wählen | „Wert wählen“, „Datei wählen…“ |
| change… | ändern… | |
| set up… | einrichten… | |
| close; done | schließen; fertig | |
| edit | bearbeiten | |
| duplicate | duplizieren | |
| reset | zurücksetzen | |
| reload | neu laden | |
| show; hide | anzeigen; ausblenden | |
| switch on, switch off | einschalten, ausschalten | „ausgeschaltet“ for “switched off” |
| enable | aktivieren | |
| start, stop | starten, beenden | |
| test | testen | „Test: {0}“ stays „Test: {0}“ |
| move up | nach oben schieben | |
| bring to front, send to back | in den Vordergrund, in den Hintergrund | |
| import…, export… | importieren…, exportieren… | |
| quit | beenden | „Coldplate beenden“ |
| fold, unfold (a panel) | einklappen, ausklappen | „{} einklappen“ |
| undo | rückgängig machen | button „Rückgängig“ |
| put back (a profile) | zurückschreiben | „Profil {0} zurückschreiben“; „zurückholen“ stays for settings and LED controllers |
| Restore Original | Ursprünglichen Stand wiederherstellen | beside „Vorherigen Stand wiederherstellen“ |

## Further terms

Decided while translating; they hold like the tables above.

| English | German | When |
|---|---|---|
| output report (USB) | der Output-Report | like „Feature-Report“ |
| release page (of a version of Coldplate) | die Versionsseite | never „Release-Seite“ |
| sleep (the computer suspended or hibernating) | der Energiesparzustand | „Bereitschaft“ and „Ruhezustand“ name the two kinds |
| CPU frequency, CPU load; processor frequency, load | CPU-Takt, CPU-Auslastung; Takt, Auslastung | |
| GPU Core, GPU Fan, GPU Power (W), GPU Memory, GPU Core Clock | GPU-Kern, GPU-Lüfter, GPU-Leistungsaufnahme, GPU-Speicher, GPU-Kerntakt | graphics card values |
| Temperature, Fan, Power (W), Voltage, Current (context “hardware monitor”); Temperature #{0} … | Temperatur, Lüfter, Leistungsaufnahme, Spannung, Strom; Temperatur #{0} … | a value of the hardware monitor in the folder of its hardware |
| Memory used (%) | Belegter Arbeitsspeicher | |
| Memory (context “hardware monitor”) | Arbeitsspeicher | the block “Memory” stays „Speicher“ |
| `{0} download`, `{0} upload` | `{0} Empfangen`, `{0} Senden` | network values |
| NVIDIA GPU `{0}` | NVIDIA-Grafikkarte `{0}` | |
| integer, rational number | Ganzzahl, Dezimalzahl | |
| One of them runs, All of them run, None of them runs | Eines läuft, Alle laufen, Keines läuft | |
| OCTO | das OCTO (es) | |
| Lost the OCTO | Verbindung zum OCTO verloren | |
| keep the state (the service) | den Zustand sichern | |
| left alone (maintenance mode) | ruhen | „Die Automatisierung ruht.“ |
| not set up sensibly | nicht sinnvoll eingerichtet | |
| hex text, checksum, structure version, read back | Hex-Text, Prüfsumme, Strukturversion, zurücklesen | |
| Alarm state | Alarmzustand | |
| radians; decimals, decimal places | Bogenmaß; Nachkommastellen | |
| one round (of a wave); starts over | ein Durchlauf; beginnt von vorn | |
| Steps (table block), In steps | Stufen, In Stufen | |
| Between rows, Straight line, Row `{0}` input | Zwischen Zeilen, Gerade, Eingang Zeile `{0}` | |
| never (saved), For ever (keep data) | nie, Nie | |
| plain characters without accents | einfache Zeichen ohne Akzente und Umlaute | |
| Display, Place, Placed (look of an element) | Anzeige, Position, Ausrichtung | |
| Left, Centre, Right, Top | Links, Mitte, Rechts, Oben | |
| Opacity, Outline, Outline width, Rounded corners | Deckkraft, Kontur, Konturstärke, Eckenradius | |
| Fill, Fill chart, Bold | Füllung, Fläche füllen, Fett | |
| Thickness, Line thickness, Line width | Stärke, Linienstärke, Linienbreite | |
| Grid lines, Axes, Angle | Gitterlinien, Achsen, Winkel | |
| Numbered every, Marked every (gauge) | Beschriftung alle, Teilstriche alle | |
| Standing (bar) | Senkrecht | |
| Write the value, unit, range | Wert, Einheit, Bereich anzeigen | |
| Highest, lowest, average (one switch); Statistics | Max., Min., Mittelwert; Statistik | the entries keep max, min, ø |
| Font, Font weight: Light, Normal, Semibold, Bold | Schriftart, Schriftstärke: Leicht, Normal, Halbfett, Fett | |
| Value axis, Time axis, Text of the axes | Werteachse, Zeitachse, Achsenbeschriftung | |
| Range: Fixed, Around the values (at least) | Bereich: Fest, Nach den Werten (mindestens) | |
| Unlit part (of a bar) | Ungefüllter Teil | |
| Label, Uses, Kind, Icon, Shows | Beschriftung, Verwendet, Art, Symbol, Zeigt | |
| Headline, Headline only (element) | Kopfzeile, Nur Kopfzeile | |
| Written as | Format | |
| Bridge gaps | Lücken überbrücken | |
| link (an override part to an input value) | verknüpfen | „verbinden“ stays for wiring blocks |
| In use, Active | In Betrieb, Aktiv | |
| Precision, Startup value | Nachkommastellen, Startwert | “Precision” chooses 0 to 3 decimal places |
| Input type (what a press does) | Eingabeart | |
| User Controls | Bedienelemente | |
| Does, Set it to | Wirkung, Setzen auf | the choices are infinitives: „Auf eine Zahl setzen“ |
| Timespan | Zeitraum | |
| Message (e-mail, MQTT, notification, event log: one entry) | Nachricht | |
| Heading, Title | Überschrift, Titel | |
| Sound; No sound, Default, Beep, Exclamation, Question, Asterisk, Information (each “(system)”), Success, Warning, Alarm, Notification 1 to 3; Play | Ton; Kein Ton, Standard, Signalton, Ausruf, Frage, Sternchen, Information (je „(System)“), Erfolg, Warnung, Alarm, Benachrichtigung 1 bis 3; Abspielen | |
| ran `{0}` | ausgeführt am `{0}` | |
| `{0}` (not there now), `{0}` (no longer there) | `{0}` (fehlt gerade), `{0}` (nicht mehr vorhanden) | |
| Holds when, On (days), than, Loads | Trifft zu, wenn; An; Vergleichswert; Lädt | “than” also stands under = and ≠ |
| None (profile) | Keines | |
| Port (0: the usual one) | Port (0: Standard) | |
| Menu Order, Edit Menu Order | Menüreihenfolge, Menüreihenfolge bearbeiten | |
| Follow the system (language) | Systemsprache | |
| Log Data (context “list of logs”), Log data (switch) | Aufzeichnungen, Daten aufzeichnen | |
| To Front, To Back (short buttons) | Ganz nach vorn, Ganz nach hinten | „Ganz“ sets them apart from „Eine Ebene nach vorn“ and the like |
| Follow (fan mode) | Folgen | |
| setup (Automatic, Manual, Fan Setup) | Einrichtung | „Lüftereinrichtung“ |
| Export File, Page files, Coldplate page | Exportdatei, Seitendateien, Coldplate-Seite | |
| Export Selected…, shown data | Auswahl exportieren…, angezeigte Daten | |
| home folder | der persönliche Ordner | |
| Kind of device, Device Information | Geräteart, Geräteinformationen | |
| Last update (of a device profile) | Zuletzt gespeichert | |
| Profile Selection, Profile Settings, Make It the Active Profile | Profilauswahl, Profileinstellungen, Dieses Profil aktivieren | |
| Run It Now; Show, Open (context “event log”) | Jetzt ausführen; Anzeigen, Öffnen | |
| Alarm reporting, Watch this limit, raised now, raised earlier | Alarmmeldung, Grenzwert überwachen, jetzt ausgelöst, zuvor ausgelöst | |
| Aqua Computer article N | Artikel N von Aqua Computer | no compound with the company name |
| issue (on the project's page) | Meldung (Issue) | the tab's name is kept in brackets |
| standard error | Standardfehlerausgabe | |
| Data Series (tab) | Datenreihen | |
| grid (that elements on a page land on); Snap to the grid, Grid size | das Raster; Am Raster ausrichten, Rastergröße | „Gitterlinien“ stays for the lines of a chart |
| copy, paste; Copy Page | kopieren, einfügen; Seite kopieren | |
| Up One Layer, Down One Layer | Eine Ebene nach vorn, Eine Ebene nach hinten | beside „Ganz nach vorn“, „Ganz nach hinten“ |
| Take It off the Desktop | Vom Desktop nehmen | |

Shortened because a picture of the page showed the text cut off:

| English | German |
|---|---|
| Keep the value across restarts | Bei Neustart behalten |
| Let the rules switch profiles | Profilwechsel per Regel |
| Automatic maintenance mode | Automatischer Wartungsmodus |
| Log and profiles are kept in | Aufzeichnungen und Profile in |
| Wait before running, s | Verzögerung, s |
| Open this page at start | Beim Start öffnen |
| firmware version | die Firmware-Version | with a hyphen like „Firmware-Aktualisierung“; after „meldet“ without an article: „Das OCTO meldet Firmware-Version 1“. „Hardwareversion“ and „Strukturversion“ stay closed up |
| a device below firmware {0}; this OCTO runs firmware {0}; tested on firmware {0} | ein Gerät mit einer Firmware unter {0}; auf diesem OCTO läuft Firmware {0}; mit Firmware {0} getestet | below a version is always „unter“ |
| settings folder | der Ordner der Einstellungen | as the button „Ordner der Einstellungen öffnen“; never „Einstellungsordner“. „Ordner der früheren Einstellungen“ for the folder of earlier settings |
| leave the device alone, not touch the device | nicht auf das Gerät zugreifen | „Coldplate greift nicht auf das Gerät zu“; passive „auf das Gerät wird nicht zugegriffen“. „ruhen“ stays for the automation in maintenance mode |
| reach (a folder, of the Flatpak) | auf … zugreifen | „Dieses Flatpak darf nicht (mehr) auf {0} zugreifen“ |
| act on the signal output; make the signal output act | auf den Signalausgang wirken; den Signalausgang schalten | „sich auswirken auf“ only for „have (no) effect on“ an output |
| pulse (of the signal output); the signal output pulses | der Impuls; der Signalausgang gibt einen Impuls aus |  |
| forget (an alarm raised earlier); for a moment; switch back on | vergessen; kurz; wieder einschalten | buttons „Vergessen“, „Trotzdem vergessen“; „kurz ausgeschaltet“; noun „das Wiedereinschalten“ |
| … Anyway (button after a question that named a risk) | Trotzdem … | „Trotzdem ändern“, „Trotzdem wechseln“, „Trotzdem vergessen“, „Trotzdem importieren“ |
| start Coldplate again | Coldplate erneut starten | „neu starten“ stays for „restart“ |
| bring back (the settings) | zurückholen | button „Zurückholen“ |
| keep a copy; as found; kept in {0}, unchanged | eine Kopie aufbewahren; vorgefunden; liegen unverändert in {0} | „Die bisherigen Einstellungen liegen in {0}“ for „the settings as they were are kept in {0}“ |
| Cannot …: {0} (window and service); cannot …: {0} (coldplatectl, lower case) | … kann nicht … werden: {0}; … lässt sich nicht …: {0} | sentence frames: „{0} kann nicht exportiert werden: {1}“, „{0} lässt sich nicht schreiben: {1}“ |
| read back differently; differ (bytes) | beim Zurücklesen abweichen; abweichen | „{n} Bytes weichen beim Zurücklesen ab“; „other bytes“ there is „weitere Bytes“ |
| left out (values or reports skipped); left out (on import) | ausgelassen; weggelassen | both as the catalogue already has them |
| reading | der Messwert | „Coldplate hat vom OCTO noch keine Messwerte“ |
| override packets | die Übersteuerungspakete |  |
| mode byte; flags (of an aquaero output); other bits | das Modus-Byte; Flags; sonstige Bits | „Flags“ is kept on purpose, printed by coldplatectl only |
| regulates speed, regulates power; speed regulation, power control; speed command | regelt die Drehzahl, regelt die Leistung; Drehzahlregelung, Leistungsregelung; der Drehzahlbefehl | aquaero outputs |
| kernel driver; out-of-tree driver | der Kernel-Treiber; die außerhalb des Kernel-Quellbaums gepflegte Version des Treibers |  |
| recording, record (coldplatectl record); node (hidraw); fan program | die Aufzeichnung, aufzeichnen; der Knoten; das Lüfterprogramm |  |
| is plugged in, is connected (a device, in coldplatectl and reasons); connected to an aquaero by aquabus | ist angeschlossen; hängt per aquabus an einem aquaero | the window's „No OCTO is connected.“ stays „Es ist kein OCTO verbunden.“ |
| web page; serve; Remote (page); phone | die Webseite; bereitstellen; Fernzugriff; das Telefon | the page for phones and its page in the window: Seite „Fernzugriff“ |
| let TCP port {0} in; Open the Port | TCP-Port {0} freigeben; Port öffnen | firewall |
| Rate limit (block); Rise per second, Fall per second; the rise, the fall | Anstiegsbegrenzer; Anstieg pro Sekunde, Abfall pro Sekunde; der Anstieg, der Abfall | beside „Begrenzer“ for the Limiter block |
| Hysteresis (block); On threshold, Off threshold | Hysterese; Einschaltschwelle, Ausschaltschwelle |  |
| release delay (of a comparison) | die Abfallverzögerung | „für die Dauer der Abfallverzögerung“; „Ein-“ and „Ausschaltverzögerung“ stay the names of the delay blocks |
| preset (of a setting or a block's input) | der Standardwert | „Leistungsvorgabe“ stays for the fan mode „Power preset“ |
| wire (noun); pins (of a wire in an imported file) | die Verbindung; die Anschlüsse | „Verbindung von hier ziehen“, „Verbindung an {} anschließen“ |
| gives (a block gives a value); works out its result; stays silent (an output action) | gibt … aus; berechnet das Ergebnis; bleibt stumm |  |
| alert (output actions that alert); Alerts | warnen; Warnungen | „Ausgabeaktionen, die warnen“ |
| the Windows software | die Windows-Software | never named otherwise |
| is taken for a pump; shows no speed; reads nothing (a sensor) | gilt als Pumpe; liefert kein Drehzahlsignal; liefert keinen Messwert | also „Drehzahlalarm“, „Durchflussalarm“, „Alarmgrenzwert“ |
| power-switch header; power button | der Anschluss für den Ein-/Aus-Taster; der Taster |  |
| Not confirmed on a device; Not yet tested on real hardware | Nicht an einem Gerät bestätigt; Noch nicht an echter Hardware getestet |  |
| Nothing was sent. / Nothing written.; repeat with --force; add --option | Nichts wurde gesendet. / Nichts geschrieben.; wiederholen Sie den Befehl mit --force; fügen Sie --option hinzu | coldplatectl |
| Warning: / warning: / Note: (coldplatectl) | Warnung: / Warnung: / Hinweis: | „Notiz“ stays for a note on a chart |
| project page; star (on GitHub); bug reports | die Projektseite; der Stern; Fehlerberichte |  |
| desktop's title bar; page heading; Minimise, Maximise, Restore | Titelleiste der Arbeitsumgebung; die Seitenüberschrift; Minimieren, Maximieren, Wiederherstellen |  |
| OCTO, QUADRO, D5 NEXT, LEAKSHIELD, aquaero (gender) | das OCTO, der QUADRO, die D5 NEXT, der LEAKSHIELD, der aquaero | a device name in a place ({0}) takes no article: „{0} meldet …“, „der Statusreport von {0}“ |
| high flow NEXT, farbwerk 360, aquastream XT and ULTIMATE, AMPINEL, poweradjust 3 (gender) | der high flow NEXT, das farbwerk 360, die aquastream, der AMPINEL, der poweradjust 3 | the high flow NEXT is also „der Durchflusssensor“, never „Durchflussmesser“ |
| Device Information; Live Readings; Restore Previous | Geräteinformationen; Aktuelle Messwerte; Vorherigen Stand wiederherstellen | page names and the button, also when quoted |
| aquabus slot (of an aquaero); PID controller (of an aquaero) | der aquabus-Platz; der PID-Regler | „Sollwertregler“ stays for the OCTO's controller with a target value |
| device collector | der Gerätesammler | also the standalone one |
| changelog; fix; settings layout | das Änderungsprotokoll; die Fehlerbehebung; der Aufbau der Einstellungen |  |
| standby (of the high flow NEXT); factory value; a sensor's rate (pulses per litre) | der Bereitschaftsbetrieb; der Werkswert; die Impulszahl |  |
| Alarm Actions, Alarm Configuration, Configuration, Information Pages, Infrared, Pumps, Time Settings, Timer, User Interface (pages only the Windows software has); ask for a page | Alarmaktionen, Alarmkonfiguration, Konfiguration, Informationsseiten, Infrarot, Pumpen, Zeiteinstellungen, Zeitschaltuhr, Benutzeroberfläche; eine Seite anfragen |  |
| unconfirmed; unverified | unbestätigt, nicht bestätigt; ungeprüft, nicht überprüft | in brackets after a label: „(unbestätigt)“, „(ungeprüft)“ |
| untested on real hardware | noch nicht an echter Hardware getestet | „Dies ist noch nicht an echter Hardware getestet.“ |
| Not for pumps or other loads. | Nicht für Pumpen oder andere Lasten. | the ending of aquaero warnings |
| Changes applied. | Änderungen übernommen. | the start of result messages |
| now reads back … (result of a change to an aquaero) | Zurückgelesen: … | „Zurückgelesen: Lüfter {0} nutzt jetzt Leistungsvorgabe {1} …“ |
| feed (a software sensor), sensor feed | speisen, die Sensoreinspeisung | |
| sending is paused | das Senden ist angehalten | |
| two-point controller (of an aquaero) | der Zweipunktregler | |
| Fan summary, Pump summary (pages of the D5 NEXT display) | Lüfterübersicht, Pumpenübersicht | |
| touch controls (D5 NEXT) | die Touch-Bedienung | |
| default label | die Standardbezeichnung | |
| hold time (of a reading) | die Haltezeit | after it a curve uses its fallback; „Wartezeit bis zum Ersatzwert“ stays for the data source block |
| Unused (LED controller) | Ungenutzt | |
