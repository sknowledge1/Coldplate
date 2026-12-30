# Changelog

## [0.11.1] - 2026-12-30

_After you changed the source of a software sensor, a fan that follows it through a virtual sensor could run too slowly or stand still for about 15 seconds; 0.1.0 to 0.11.0 have this fault, which was shown in 0.11.0 with a simulated OCTO._

### Changed

- Update zbus to 5.19.2 and zvariant to 5.15.2 (RUSTSEC-2026-0740, RUSTSEC-2026-0741) ([#837](https://github.com/sknowledge1/Coldplate/pull/837))

### Fixed

- Keep a software sensor's reading in its own unit after you change or remove its source ([#838](https://github.com/sknowledge1/Coldplate/pull/838))

## [0.11.0] - 2026-12-29

_Check a pump's number before you leave its field, because a typo can now stop the pump, and if you still use USB values saved by 0.2.0 or older, check the fallback power before you update, choose those values again, also for shutdown actions, and set old flow limits and curves in l/h, a tenth of the old number._

### Changed

- **Breaking:** Restore high flow NEXT and farbwerk 360 JSON pages only with service, save and backup ([#778](https://github.com/sknowledge1/Coldplate/pull/778))
- **Breaking:** Write `fan8`, not `fan08`, in `coldplatectl name` ([#791](https://github.com/sknowledge1/Coldplate/pull/791))
- **Breaking:** Choose an OCTO with `octo remember SERIAL --apply`, without the old serial or `none` ([#784](https://github.com/sknowledge1/Coldplate/pull/784))
- Change a marked pump at once in the window and web page, without a question first ([#803](https://github.com/sknowledge1/Coldplate/pull/803))
- Start the service without a delay; one you set earlier goes back to 0 seconds once ([#758](https://github.com/sknowledge1/Coldplate/pull/758))
- Ask before you delete an item that an OCTO pump or a critical output action needs ([#809](https://github.com/sknowledge1/Coldplate/pull/809))
- Show new input values on a page at once ([#753](https://github.com/sknowledge1/Coldplate/pull/753))
- Ask a single NVIDIA card again after 1 second when one answer came a little late ([#756](https://github.com/sknowledge1/Coldplate/pull/756))
- Keep farbwerk 360, high flow NEXT and D5 NEXT light pages open during a save ([#767](https://github.com/sknowledge1/Coldplate/pull/767), [#771](https://github.com/sknowledge1/Coldplate/pull/771), [#773](https://github.com/sknowledge1/Coldplate/pull/773))
- Open the farbwerk 360 pages RGBpx and Sensors at once with the last settings read ([#785](https://github.com/sknowledge1/Coldplate/pull/785))
- Show aquaero fan voltage, and the high flow NEXT's flow correction in % ([#813](https://github.com/sknowledge1/Coldplate/pull/813))
- Name the reason in the system's password window ([#776](https://github.com/sknowledge1/Coldplate/pull/776))
- Report a failed QUADRO restore in `coldplatectl` as for the other devices ([#777](https://github.com/sknowledge1/Coldplate/pull/777))

### Added

- Start the service before login from the Service page; tried in virtual machines only ([#723](https://github.com/sknowledge1/Coldplate/pull/723))
- Give an aquaero 5 or 6 your own names for sensors, fans and controllers ([#812](https://github.com/sknowledge1/Coldplate/pull/812))
- Set the start temperature of an aquaero 5 or 6 curve; never tried on a real aquaero ([#796](https://github.com/sknowledge1/Coldplate/pull/796), [#804](https://github.com/sknowledge1/Coldplate/pull/804))
- Edit aquaero targets and curve points on virtual sensors 1 and 2; not tried on a real one ([#811](https://github.com/sknowledge1/Coldplate/pull/811))
- Rename the sensors of an aquaero 4 and save the names; never tried on a real one ([#763](https://github.com/sknowledge1/Coldplate/pull/763))
- Show an aquaero 4's fan control, alarms, clock, relay times, profile and key lock ([#752](https://github.com/sknowledge1/Coldplate/pull/752), [#766](https://github.com/sknowledge1/Coldplate/pull/766), [#783](https://github.com/sknowledge1/Coldplate/pull/783), [#787](https://github.com/sknowledge1/Coldplate/pull/787))
- Show an aquaero 4's flow sensor, heat and devices on aquabus ([#774](https://github.com/sknowledge1/Coldplate/pull/774), [#792](https://github.com/sknowledge1/Coldplate/pull/792), [#795](https://github.com/sknowledge1/Coldplate/pull/795))
- Scroll device and settings pages with Page Up, Page Down, Home, End, Up and Down ([#810](https://github.com/sknowledge1/Coldplate/pull/810))

### Removed

- **Breaking:** Stop renaming USB values saved before 0.3.0; choose such values again ([#805](https://github.com/sknowledge1/Coldplate/pull/805))
- **Breaking:** Remove 12 `coldplatectl` commands for QUADRO, high flow NEXT and farbwerk 360 ([#755](https://github.com/sknowledge1/Coldplate/pull/755))

### Fixed

- Hear sleep notices from the login service alone, not from other programs ([`f0ce745`](https://github.com/sknowledge1/Coldplate/commit/f0ce74583de25a6bd9cb32ed5300b80af0a3cffa))
- Hide the device key in `coldplatectl probe` even if a report starts with the serial number ([`04dcd5b`](https://github.com/sknowledge1/Coldplate/commit/04dcd5b7dce8a327b259630cd9ed77b4462cc143))
- Name the output action in the log when its command fails, never the command itself ([`571c7a2`](https://github.com/sknowledge1/Coldplate/commit/571c7a2eb3837c2bccb1a6d71d46a1615e39274e))
- Count the click you make right after a typed number ([#762](https://github.com/sknowledge1/Coldplate/pull/762), [#768](https://github.com/sknowledge1/Coldplate/pull/768), [#779](https://github.com/sknowledge1/Coldplate/pull/779), [#781](https://github.com/sknowledge1/Coldplate/pull/781))
- Hear about sleep again after the connection to the login service was lost ([#765](https://github.com/sknowledge1/Coldplate/pull/765))
- Keep mouse and keyboard inside an open question about a pump, copy, alarm or profile ([#775](https://github.com/sknowledge1/Coldplate/pull/775))
- Send a program that leaves the service its last answer ([#790](https://github.com/sknowledge1/Coldplate/pull/790))
- Refuse Undo of an aquaero change on the web page after a reconnect or another change ([#811](https://github.com/sknowledge1/Coldplate/pull/811))

## [0.10.0] - 2026-12-27

_A later version removes the twelve `coldplatectl` commands that change QUADRO, high flow NEXT and farbwerk 360 settings._

### Changed

- Take a typed number or text at a click elsewhere; Esc drops it ([#734](https://github.com/sknowledge1/Coldplate/pull/734))
- Allow a D5 NEXT coolant alarm limit up to 100 °C, after a warning; untested on a pump ([#729](https://github.com/sknowledge1/Coldplate/pull/729))
- Take the device collector out of the package; it is downloaded from GitHub when needed ([#676](https://github.com/sknowledge1/Coldplate/pull/676))
- Open no other row of an aquaero page while a change waits for review or Discard ([#734](https://github.com/sknowledge1/Coldplate/pull/734))
- Undo a farbwerk 360 controller change from any exact copy without `--unknown-bytes` ([#748](https://github.com/sknowledge1/Coldplate/pull/748))
- Wait 30 seconds, no longer 10, until the service greets `coldplatectl farbwerk360` ([#747](https://github.com/sknowledge1/Coldplate/pull/747))
- Clear OCTO overrides faster in `coldplatectl`, Ctrl-C ends it at once; untested on an OCTO ([#750](https://github.com/sknowledge1/Coldplate/pull/750))

### Added

- Undo the last setting changed on an OCTO fan's page; untested on a real OCTO ([#731](https://github.com/sknowledge1/Coldplate/pull/731))
- Open, update and remove the device collector on a page of its own ([#676](https://github.com/sknowledge1/Coldplate/pull/676))

### Removed

- Remove `coldplated sensors`; name only missing sensor sources in the service's log ([#743](https://github.com/sknowledge1/Coldplate/pull/743))
- Drop the guessed `flow.sensor` from `coldplatectl quadro get`, driver history from `probe` ([#738](https://github.com/sknowledge1/Coldplate/pull/738), [#745](https://github.com/sknowledge1/Coldplate/pull/745))
- Drop the parts list file from releases and `--group` from `install-udev-rule.sh` ([#730](https://github.com/sknowledge1/Coldplate/pull/730))

### Fixed

- Connect a dragged wire to the input under the pointer, not one above; check your wires ([#728](https://github.com/sknowledge1/Coldplate/pull/728))
- Say when Coldplate removed the password of a mail or MQTT account without a user name ([#733](https://github.com/sknowledge1/Coldplate/pull/733))
- Show long source names, German element buttons and narrow OCTO fan pages in full ([#739](https://github.com/sknowledge1/Coldplate/pull/739))
- Give screen readers the value of sliders with a unit; not tried with a screen reader ([#739](https://github.com/sknowledge1/Coldplate/pull/739))

## [0.9.0] - 2026-12-26

_A later version removes the `coldplatectl` commands that change QUADRO, high flow NEXT and farbwerk 360 settings._

### Changed

- Ask before an OCTO change or a profile loaded by hand slows a marked pump ([#651](https://github.com/sknowledge1/Coldplate/pull/651), [#655](https://github.com/sknowledge1/Coldplate/pull/655), [#663](https://github.com/sknowledge1/Coldplate/pull/663), [#664](https://github.com/sknowledge1/Coldplate/pull/664), [#666](https://github.com/sknowledge1/Coldplate/pull/666))
- Refuse numbers outside the limits instead of changing them, in the window and web page ([#646](https://github.com/sknowledge1/Coldplate/pull/646), [#661](https://github.com/sknowledge1/Coldplate/pull/661), [#674](https://github.com/sknowledge1/Coldplate/pull/674))
- Turn two D5 NEXT Display switches round to match the Windows software; settings stay ([#612](https://github.com/sknowledge1/Coldplate/pull/612))
- Draw D5 NEXT curves wide; pick its flow sensor, set offsets by slider, untested on a pump ([#605](https://github.com/sknowledge1/Coldplate/pull/605), [#628](https://github.com/sknowledge1/Coldplate/pull/628))
- Open OCTO targets and RGBpx colours in side panels, with one strip open at a time ([#606](https://github.com/sknowledge1/Coldplate/pull/606), [#620](https://github.com/sknowledge1/Coldplate/pull/620), [#638](https://github.com/sknowledge1/Coldplate/pull/638))
- Edit QUADRO names, limits and power in place, untested on hardware; pick LEDs on a strip ([#639](https://github.com/sknowledge1/Coldplate/pull/639), [#642](https://github.com/sknowledge1/Coldplate/pull/642), [#706](https://github.com/sknowledge1/Coldplate/pull/706), [#711](https://github.com/sknowledge1/Coldplate/pull/711), [#717](https://github.com/sknowledge1/Coldplate/pull/717))
- Open lists at the chosen entry, value lists unfiltered and new page elements in view ([#714](https://github.com/sknowledge1/Coldplate/pull/714), [#715](https://github.com/sknowledge1/Coldplate/pull/715), [#716](https://github.com/sknowledge1/Coldplate/pull/716))
- Name an Out block's sensor or action; pick a source with a plus on an empty QUADRO sensor ([#719](https://github.com/sknowledge1/Coldplate/pull/719), [#720](https://github.com/sknowledge1/Coldplate/pull/720))
- Download less for updates and for the live readings of the web page ([#692](https://github.com/sknowledge1/Coldplate/pull/692), [#713](https://github.com/sknowledge1/Coldplate/pull/713))
- Use less processor time for alarms, gauges, charts, Home Assistant and screen sharing ([#678](https://github.com/sknowledge1/Coldplate/pull/678), [#679](https://github.com/sknowledge1/Coldplate/pull/679), [#680](https://github.com/sknowledge1/Coldplate/pull/680), [#681](https://github.com/sknowledge1/Coldplate/pull/681), [#683](https://github.com/sknowledge1/Coldplate/pull/683), [#687](https://github.com/sknowledge1/Coldplate/pull/687))

### Added

- Say what a following fan reacts to; sort a typed QUADRO curve point in ([#684](https://github.com/sknowledge1/Coldplate/pull/684))
- Return to the last AppImage if a new one fails at its start, from the next update on ([#659](https://github.com/sknowledge1/Coldplate/pull/659))
- Read an aquaero 4's temperatures, flow and fan speeds, untested on hardware ([#682](https://github.com/sknowledge1/Coldplate/pull/682))
- Show all aquaero controllers in use on one page; chart a fan's power over five minutes ([#644](https://github.com/sknowledge1/Coldplate/pull/644), [#685](https://github.com/sknowledge1/Coldplate/pull/685))
- Edit the timeout and fallback of an aquaero's software sensors, untested on hardware ([#611](https://github.com/sknowledge1/Coldplate/pull/611))
- Name a D5 NEXT's outputs and sensors, untested on a pump; allow longer profile names ([#643](https://github.com/sknowledge1/Coldplate/pull/643), [#704](https://github.com/sknowledge1/Coldplate/pull/704))

### Fixed

- Forget a mail or MQTT password if its server or user name changes; keep it on a rename ([`a1a6004`](https://github.com/sknowledge1/Coldplate/commit/a1a60047efdd8d1e997167e523a613170fe38d9d))
- Keep the AppImage's own library setting from the programs it opens ([`523a5b8`](https://github.com/sknowledge1/Coldplate/commit/523a5b884408603146c9b2243a9af04c71a8e19f))
- Accept Keep or Put Back after an OCTO fan change; store Retry Save in the profile ([#648](https://github.com/sknowledge1/Coldplate/pull/648), [#660](https://github.com/sknowledge1/Coldplate/pull/660))
- Keep more typed values and changes when you click elsewhere or close; show failed saves ([#637](https://github.com/sknowledge1/Coldplate/pull/637), [#652](https://github.com/sknowledge1/Coldplate/pull/652), [#654](https://github.com/sknowledge1/Coldplate/pull/654), [#661](https://github.com/sknowledge1/Coldplate/pull/661), [#665](https://github.com/sknowledge1/Coldplate/pull/665))
- Name the profile an OCTO import belongs to; keep Home Assistant's access after a rename ([#672](https://github.com/sknowledge1/Coldplate/pull/672), [#673](https://github.com/sknowledge1/Coldplate/pull/673))
- Keep stored values and records over a restart; drop old readings seconds after waking ([#653](https://github.com/sknowledge1/Coldplate/pull/653), [#662](https://github.com/sknowledge1/Coldplate/pull/662), [#667](https://github.com/sknowledge1/Coldplate/pull/667), [#668](https://github.com/sknowledge1/Coldplate/pull/668))
- Open the window without libxkbcommon-x11, with a slow graphics driver, and sooner ([#649](https://github.com/sknowledge1/Coldplate/pull/649), [#690](https://github.com/sknowledge1/Coldplate/pull/690), [#712](https://github.com/sknowledge1/Coldplate/pull/712))
- Refuse a software sensor fed by itself; a saved one with no other source gets no value ([#634](https://github.com/sknowledge1/Coldplate/pull/634))
- Log failed alarm actions and shut down without `gdbus`; give each export its own file ([#632](https://github.com/sknowledge1/Coldplate/pull/632), [#650](https://github.com/sknowledge1/Coldplate/pull/650))
- Fit long texts; correct chart labels and gradients; make unused modes readable in dark ([#607](https://github.com/sknowledge1/Coldplate/pull/607), [#608](https://github.com/sknowledge1/Coldplate/pull/608), [#618](https://github.com/sknowledge1/Coldplate/pull/618), [#624](https://github.com/sknowledge1/Coldplate/pull/624), [#686](https://github.com/sknowledge1/Coldplate/pull/686), [#707](https://github.com/sknowledge1/Coldplate/pull/707), [#709](https://github.com/sknowledge1/Coldplate/pull/709))
- Print OCTO software sensors in their own unit in `coldplatectl status` ([#636](https://github.com/sknowledge1/Coldplate/pull/636))
- Go on with a device report after trouble with a slow pump or one of the devices ([#623](https://github.com/sknowledge1/Coldplate/pull/623), [#635](https://github.com/sknowledge1/Coldplate/pull/635), [#656](https://github.com/sknowledge1/Coldplate/pull/656))

## [0.8.0] - 2026-12-24

_Coldplate now installs new releases by itself unless switched off, and the OCTO's flow on firmware 1020 reads a tenth of its earlier value._

### Changed

- **Breaking:** Install new releases, betas too, and restart the service into them, unless switched off ([#534](https://github.com/sknowledge1/Coldplate/pull/534), [#582](https://github.com/sknowledge1/Coldplate/pull/582))
- **Breaking:** Save screenshots in `Coldplate/screenshot` under Documents, without a choice of folder ([#528](https://github.com/sknowledge1/Coldplate/pull/528))
- Show all devices on a new web page, also without an OCTO, but only one OCTO at a time ([#550](https://github.com/sknowledge1/Coldplate/pull/550), [#551](https://github.com/sknowledge1/Coldplate/pull/551), [#553](https://github.com/sknowledge1/Coldplate/pull/553), [#571](https://github.com/sknowledge1/Coldplate/pull/571))
- Show QUADRO, D5 NEXT and aquaero fans in the OCTO's layout; call Device Details System ([#562](https://github.com/sknowledge1/Coldplate/pull/562), [#574](https://github.com/sknowledge1/Coldplate/pull/574), [#580](https://github.com/sknowledge1/Coldplate/pull/580), [#597](https://github.com/sknowledge1/Coldplate/pull/597), [#603](https://github.com/sknowledge1/Coldplate/pull/603))
- Turn an OCTO fan's start boost on or off for the fans that follow it too, except pumps ([#540](https://github.com/sknowledge1/Coldplate/pull/540))
- Change an OCTO fan's override in the window in its own dialog, and only after Apply ([#527](https://github.com/sknowledge1/Coldplate/pull/527), [#539](https://github.com/sknowledge1/Coldplate/pull/539), [#558](https://github.com/sknowledge1/Coldplate/pull/558))
- Arrange the OCTO's Fans, RGBpx, Profiles and System pages like the Windows software ([#527](https://github.com/sknowledge1/Coldplate/pull/527), [#539](https://github.com/sknowledge1/Coldplate/pull/539), [#555](https://github.com/sknowledge1/Coldplate/pull/555), [#558](https://github.com/sknowledge1/Coldplate/pull/558), [#587](https://github.com/sknowledge1/Coldplate/pull/587), [#589](https://github.com/sknowledge1/Coldplate/pull/589), [#592](https://github.com/sknowledge1/Coldplate/pull/592), [#593](https://github.com/sknowledge1/Coldplate/pull/593))
- Accept a decimal comma in the window; step OCTO presets, fallback and scales by 0.1 ([#540](https://github.com/sknowledge1/Coldplate/pull/540), [#541](https://github.com/sknowledge1/Coldplate/pull/541), [#555](https://github.com/sknowledge1/Coldplate/pull/555), [#558](https://github.com/sknowledge1/Coldplate/pull/558))
- Name the high flow NEXT's readings Flow before corrections and Flow after corrections ([#548](https://github.com/sknowledge1/Coldplate/pull/548))

### Added

- Send computer readings to an aquaero's software sensors, untested on real hardware ([#586](https://github.com/sknowledge1/Coldplate/pull/586))
- Change QUADRO, aquaero, D5 NEXT and aquastream XT fans from the web page ([#551](https://github.com/sknowledge1/Coldplate/pull/551), [#553](https://github.com/sknowledge1/Coldplate/pull/553), [#571](https://github.com/sknowledge1/Coldplate/pull/571))
- Undo changes on the web page; make an OCTO's fans, not its pumps, quieter or cooler ([#551](https://github.com/sknowledge1/Coldplate/pull/551), [#553](https://github.com/sknowledge1/Coldplate/pull/553), [#571](https://github.com/sknowledge1/Coldplate/pull/571))
- Change D5 NEXT alarms and display, hold a flow, switch four profiles, untested on a pump ([#574](https://github.com/sknowledge1/Coldplate/pull/574), [#577](https://github.com/sknowledge1/Coldplate/pull/577), [#581](https://github.com/sknowledge1/Coldplate/pull/581))
- Set D5 NEXT controller speed, start boost, hold minimum and rainbow, untested on a pump ([#596](https://github.com/sknowledge1/Coldplate/pull/596), [#600](https://github.com/sknowledge1/Coldplate/pull/600), [#604](https://github.com/sknowledge1/Coldplate/pull/604))
- Restart the service after a crash or a hang, and log its last message at the next start ([#547](https://github.com/sknowledge1/Coldplate/pull/547), [#554](https://github.com/sknowledge1/Coldplate/pull/554), [#565](https://github.com/sknowledge1/Coldplate/pull/565))
- Preview OCTO, QUADRO and farbwerk 360 effects; pick LED colours with a wheel and sliders ([#539](https://github.com/sknowledge1/Coldplate/pull/539), [#540](https://github.com/sknowledge1/Coldplate/pull/540), [#556](https://github.com/sknowledge1/Coldplate/pull/556), [#568](https://github.com/sknowledge1/Coldplate/pull/568), [#601](https://github.com/sknowledge1/Coldplate/pull/601))
- List pages in the Windows software's order, missing ones too; ask for one with a report ([#543](https://github.com/sknowledge1/Coldplate/pull/543), [#567](https://github.com/sknowledge1/Coldplate/pull/567), [#599](https://github.com/sknowledge1/Coldplate/pull/599))
- Make a virtual copy of your devices for our tests, or open the bug form, from Help ([#554](https://github.com/sknowledge1/Coldplate/pull/554), [#575](https://github.com/sknowledge1/Coldplate/pull/575), [#576](https://github.com/sknowledge1/Coldplate/pull/576), [#594](https://github.com/sknowledge1/Coldplate/pull/594), [#595](https://github.com/sknowledge1/Coldplate/pull/595))

### Removed

- Remove most raw values, the Service page's sensor list and the web page's chart of current ([#562](https://github.com/sknowledge1/Coldplate/pull/562), [#571](https://github.com/sknowledge1/Coldplate/pull/571))

### Fixed

- **Breaking:** Show the OCTO's flow on firmware 1020 at a tenth of before; check limits set for it ([#546](https://github.com/sknowledge1/Coldplate/pull/546))
- Release linked OCTO output offsets and scales that slow a fan if the service is stopped ([#549](https://github.com/sknowledge1/Coldplate/pull/549))
- Include the number typed last in Review Changes ([#602](https://github.com/sknowledge1/Coldplate/pull/602))
- Ask before an override on the web page slows a pump ([#571](https://github.com/sknowledge1/Coldplate/pull/571))
- Open the window from the tray, except in Flatpak, if the service started first ([#569](https://github.com/sknowledge1/Coldplate/pull/569))
- Open 51-byte aquastream XT settings; report OCTO 1020, longer D5 NEXT and LEAKSHIELD data ([#529](https://github.com/sknowledge1/Coldplate/pull/529), [#545](https://github.com/sknowledge1/Coldplate/pull/545))

## [0.7.0] - 2026-12-20

_Release files now carry their version in their names, and the service sends anonymous weekly telemetry unless switched off._

### Changed

- **Breaking:** Name each release file with its version, such as `Coldplate-0.7.0-x86_64.AppImage` ([#357](https://github.com/sknowledge1/Coldplate/pull/357))
- **Breaking:** Need the service for `coldplatectl` changes to OCTO, QUADRO, high flow NEXT, farbwerk 360 ([#428](https://github.com/sknowledge1/Coldplate/pull/428), [#418](https://github.com/sknowledge1/Coldplate/pull/418), [#419](https://github.com/sknowledge1/Coldplate/pull/419), [#422](https://github.com/sknowledge1/Coldplate/pull/422))
- **Breaking:** Refuse direct writes to a device while the service uses it ([#412](https://github.com/sknowledge1/Coldplate/pull/412))
- Keep each QUADRO's and aquaero's settings, pages and readings with that controller ([#240](https://github.com/sknowledge1/Coldplate/pull/240), [#242](https://github.com/sknowledge1/Coldplate/pull/242), [#244](https://github.com/sknowledge1/Coldplate/pull/244), [#246](https://github.com/sknowledge1/Coldplate/pull/246), [#296](https://github.com/sknowledge1/Coldplate/pull/296), [#433](https://github.com/sknowledge1/Coldplate/pull/433))
- Save OCTO edits into the active profile, check each copy first and hold interrupted saves ([#255](https://github.com/sknowledge1/Coldplate/pull/255), [#426](https://github.com/sknowledge1/Coldplate/pull/426), [#445](https://github.com/sknowledge1/Coldplate/pull/445))
- Leave 200 ms between control requests, also across programs ([#414](https://github.com/sknowledge1/Coldplate/pull/414))

### Added

- Send an anonymous weekly report of models and Linux setup, unless switched off ([#256](https://github.com/sknowledge1/Coldplate/pull/256))
- Calibrate and restore the high flow NEXT's sensors, alarms, display, lighting and names ([#252](https://github.com/sknowledge1/Coldplate/pull/252), [#253](https://github.com/sknowledge1/Coldplate/pull/253), [#258](https://github.com/sknowledge1/Coldplate/pull/258), [#261](https://github.com/sknowledge1/Coldplate/pull/261), [#262](https://github.com/sknowledge1/Coldplate/pull/262), [#263](https://github.com/sknowledge1/Coldplate/pull/263), [#303](https://github.com/sknowledge1/Coldplate/pull/303), [#304](https://github.com/sknowledge1/Coldplate/pull/304), [#305](https://github.com/sknowledge1/Coldplate/pull/305))
- Show, edit and restore the D5 NEXT's pump, fan, lighting and coolant alarm ([#273](https://github.com/sknowledge1/Coldplate/pull/273), [#274](https://github.com/sknowledge1/Coldplate/pull/274), [#275](https://github.com/sknowledge1/Coldplate/pull/275), [#276](https://github.com/sknowledge1/Coldplate/pull/276), [#277](https://github.com/sknowledge1/Coldplate/pull/277), [#278](https://github.com/sknowledge1/Coldplate/pull/278), [#358](https://github.com/sknowledge1/Coldplate/pull/358), [#415](https://github.com/sknowledge1/Coldplate/pull/415))
- Edit and restore the farbwerk 360's lighting, offsets and settings backups ([#267](https://github.com/sknowledge1/Coldplate/pull/267), [#269](https://github.com/sknowledge1/Coldplate/pull/269), [#270](https://github.com/sknowledge1/Coldplate/pull/270), [#307](https://github.com/sknowledge1/Coldplate/pull/307), [#372](https://github.com/sknowledge1/Coldplate/pull/372))
- Edit aquaero fan modes, presets, PID targets and curve points with undo ([#283](https://github.com/sknowledge1/Coldplate/pull/283), [#285](https://github.com/sknowledge1/Coldplate/pull/285), [#286](https://github.com/sknowledge1/Coldplate/pull/286), [#287](https://github.com/sknowledge1/Coldplate/pull/287), [#297](https://github.com/sknowledge1/Coldplate/pull/297), [#301](https://github.com/sknowledge1/Coldplate/pull/301), [#302](https://github.com/sknowledge1/Coldplate/pull/302), [#436](https://github.com/sknowledge1/Coldplate/pull/436))
- Monitor several aquaero controllers at once, with aquabus pump and output readings ([#327](https://github.com/sknowledge1/Coldplate/pull/327), [#330](https://github.com/sknowledge1/Coldplate/pull/330), [#340](https://github.com/sknowledge1/Coldplate/pull/340), [#343](https://github.com/sknowledge1/Coldplate/pull/343))
- Edit QUADRO lighting, compare its Windows software backups and use Automatic Setup ([#332](https://github.com/sknowledge1/Coldplate/pull/332), [#333](https://github.com/sknowledge1/Coldplate/pull/333), [#339](https://github.com/sknowledge1/Coldplate/pull/339), [#344](https://github.com/sknowledge1/Coldplate/pull/344), [#371](https://github.com/sknowledge1/Coldplate/pull/371), [#425](https://github.com/sknowledge1/Coldplate/pull/425))
- Show readings and an overview for six more device families, and more LEAKSHIELD readings ([#271](https://github.com/sknowledge1/Coldplate/pull/271), [#279](https://github.com/sknowledge1/Coldplate/pull/279), [#289](https://github.com/sknowledge1/Coldplate/pull/289), [#290](https://github.com/sknowledge1/Coldplate/pull/290), [#291](https://github.com/sknowledge1/Coldplate/pull/291), [#292](https://github.com/sknowledge1/Coldplate/pull/292), [#293](https://github.com/sknowledge1/Coldplate/pull/293), [#369](https://github.com/sknowledge1/Coldplate/pull/369))
- Change the aquastream XT's fan power in the window ([#411](https://github.com/sknowledge1/Coldplate/pull/411), [#507](https://github.com/sknowledge1/Coldplate/pull/507))
- Let OCTO lighting follow a shared screen or its own sound source, and edit Sound flash ([#265](https://github.com/sknowledge1/Coldplate/pull/265), [#266](https://github.com/sknowledge1/Coldplate/pull/266), [#268](https://github.com/sknowledge1/Coldplate/pull/268))
- Preview what a device keeps before a backup restore ([#510](https://github.com/sknowledge1/Coldplate/pull/510), [#512](https://github.com/sknowledge1/Coldplate/pull/512), [#514](https://github.com/sknowledge1/Coldplate/pull/514), [#516](https://github.com/sknowledge1/Coldplate/pull/516))
- Report all connected devices in one device report, from the window too ([`588d1d1`](https://github.com/sknowledge1/Coldplate/commit/588d1d1), [#400](https://github.com/sknowledge1/Coldplate/pull/400))

### Removed

- **Breaking:** Remove the 13 `coldplatectl homeassistant` commands that only copied a window setting ([#416](https://github.com/sknowledge1/Coldplate/pull/416))
- **Breaking:** Drop the test senders and the aquaero's direct speed and mode writes from `coldplatectl` ([#409](https://github.com/sknowledge1/Coldplate/pull/409), [#406](https://github.com/sknowledge1/Coldplate/pull/406), [#423](https://github.com/sknowledge1/Coldplate/pull/423))

### Fixed

- Keep OCTO edits with their controller, and the open device page, across restarts ([#346](https://github.com/sknowledge1/Coldplate/pull/346), [#347](https://github.com/sknowledge1/Coldplate/pull/347), [#348](https://github.com/sknowledge1/Coldplate/pull/348), [#366](https://github.com/sknowledge1/Coldplate/pull/366), [#520](https://github.com/sknowledge1/Coldplate/pull/520))
- Keep the OCTO connected while the USB bus is busy, and wait for flow after a reconnect ([#443](https://github.com/sknowledge1/Coldplate/pull/443), [#482](https://github.com/sknowledge1/Coldplate/pull/482))
- Check speed alarms along the whole fan chain ([#461](https://github.com/sknowledge1/Coldplate/pull/461))
- Leave time for sensor packets while data logs and exports are written ([#241](https://github.com/sknowledge1/Coldplate/pull/241), [#243](https://github.com/sknowledge1/Coldplate/pull/243))
- Report why a hotkey or output action failed, and keep old device hotkeys from firing ([#360](https://github.com/sknowledge1/Coldplate/pull/360), [#363](https://github.com/sknowledge1/Coldplate/pull/363), [#364](https://github.com/sknowledge1/Coldplate/pull/364), [#368](https://github.com/sknowledge1/Coldplate/pull/368))

## [0.6.1] - 2026-12-14

_Later releases carry their version in their file names, and an AppImage before 0.6.1 finds them only after this update._

### Changed

- Find releases whose AppImage and checksum files carry their version ([#352](https://github.com/sknowledge1/Coldplate/pull/352))

## [0.6.0] - 2026-12-12

### Changed

- **Breaking:** Require proof of origin or `--unknown-bytes` for unexplained restore changes ([#236](https://github.com/sknowledge1/Coldplate/pull/236))
- Match a program in an automation by its full name, ignoring case ([#199](https://github.com/sknowledge1/Coldplate/pull/199))
- Report what an aquaero speed command sent and how to check the result ([#188](https://github.com/sknowledge1/Coldplate/pull/188), [#191](https://github.com/sknowledge1/Coldplate/pull/191))
- Show which udev installation command works for each package ([#213](https://github.com/sknowledge1/Coldplate/pull/213))

### Added

- Monitor the PC and OCTO from Home Assistant on the local network ([#219](https://github.com/sknowledge1/Coldplate/pull/219), [#232](https://github.com/sknowledge1/Coldplate/pull/232))
- Let Home Assistant switch selected profiles, set inputs and supply sensor values ([#237](https://github.com/sknowledge1/Coldplate/pull/237))
- Offer local discovery and a Water minus room sensor on the Remote page ([#237](https://github.com/sknowledge1/Coldplate/pull/237))
- Show each QUADRO’s own fans, sensors, supply voltage and firmware ([#230](https://github.com/sknowledge1/Coldplate/pull/230))
- Offer recovery for damaged service state and a review of the OCTO alarms ([#227](https://github.com/sknowledge1/Coldplate/pull/227))
- Explain why an OCTO is unavailable on first start ([#215](https://github.com/sknowledge1/Coldplate/pull/215))

### Fixed

- Wait for the right OCTO before a global profile applies device settings ([#234](https://github.com/sknowledge1/Coldplate/pull/234))
- Check settings and names together before an OCTO import writes either ([#233](https://github.com/sknowledge1/Coldplate/pull/233))
- Keep temporary alarm changes out of saved OCTO settings ([#223](https://github.com/sknowledge1/Coldplate/pull/223))
- Preserve other fan and strip values when changing overrides from the command line ([#229](https://github.com/sknowledge1/Coldplate/pull/229))
- Keep pending saves with their OCTO across a disconnect ([#228](https://github.com/sknowledge1/Coldplate/pull/228))
- Keep refused settings out of the next start and identify unreadable service settings ([#231](https://github.com/sknowledge1/Coldplate/pull/231), [#200](https://github.com/sknowledge1/Coldplate/pull/200))
- Leave time for software sensors during a queue of edits ([#220](https://github.com/sknowledge1/Coldplate/pull/220))
- Reject non-finite settings and keep linked overrides within their limits ([#197](https://github.com/sknowledge1/Coldplate/pull/197), [#198](https://github.com/sknowledge1/Coldplate/pull/198))
- Report failed e-mail and MQTT deliveries once ([#221](https://github.com/sknowledge1/Coldplate/pull/221))
- Keep the service running when a thread or a client connection fails ([#203](https://github.com/sknowledge1/Coldplate/pull/203), [#202](https://github.com/sknowledge1/Coldplate/pull/202))
- Read logged values after the clock goes back ([#201](https://github.com/sknowledge1/Coldplate/pull/201))
- Restore desktop pages when a screen returns or changes scale ([#195](https://github.com/sknowledge1/Coldplate/pull/195), [#210](https://github.com/sknowledge1/Coldplate/pull/210))
- Read exported pages back and draw charts with very small ranges ([#196](https://github.com/sknowledge1/Coldplate/pull/196), [#206](https://github.com/sknowledge1/Coldplate/pull/206))
- Open a large window maximised when it would extend beyond the screen ([#214](https://github.com/sknowledge1/Coldplate/pull/214))
- Limit socket lines, mail replies and audio band ranges ([#205](https://github.com/sknowledge1/Coldplate/pull/205), [#204](https://github.com/sknowledge1/Coldplate/pull/204))

## [0.5.0] - 2026-12-06

### Changed

- **Breaking:** Need `--unknown-bytes` to restore OCTO bytes Coldplate does not know ([#179](https://github.com/sknowledge1/Coldplate/pull/179))
- **Breaking:** Refuse keys other than `output1` to `output4` in `coldplatectl aquaero set` ([#140](https://github.com/sknowledge1/Coldplate/pull/140))
- Label sizes in bytes GiB and MiB; the numbers stay the same ([#122](https://github.com/sknowledge1/Coldplate/pull/122))
- Know OCTO 1019, QUADRO 1032 and farbwerk 360 1022; name f003 "high flow USB / MPS" ([#147](https://github.com/sknowledge1/Coldplate/pull/147), [#145](https://github.com/sknowledge1/Coldplate/pull/145))
- Say in `probe`, `aquaero set` and `aquaero speed` that the pwm files set a preset ([#95](https://github.com/sknowledge1/Coldplate/pull/95), [#97](https://github.com/sknowledge1/Coldplate/pull/97), [#98](https://github.com/sknowledge1/Coldplate/pull/98))
- Shorten `probe` for an aquaero's unused interfaces and for the older devices ([#96](https://github.com/sknowledge1/Coldplate/pull/96), [#146](https://github.com/sknowledge1/Coldplate/pull/146), [#155](https://github.com/sknowledge1/Coldplate/pull/155))

### Added

- Read an aquaero's sensors and fans in the service, read-only, and show them on its page ([#138](https://github.com/sknowledge1/Coldplate/pull/138), [#150](https://github.com/sknowledge1/Coldplate/pull/150), [#141](https://github.com/sknowledge1/Coldplate/pull/141))
- Show sensors, controllers and power limits in `aquaero status` and `aquaero get` ([#106](https://github.com/sknowledge1/Coldplate/pull/106), [#153](https://github.com/sknowledge1/Coldplate/pull/153), [#101](https://github.com/sknowledge1/Coldplate/pull/101), [#139](https://github.com/sknowledge1/Coldplate/pull/139), [#151](https://github.com/sknowledge1/Coldplate/pull/151))
- Say what an aquaero does before `aquaero speed` sends 0 % to a PWM output ([#152](https://github.com/sknowledge1/Coldplate/pull/152))
- Show unknown setup bits in `get`; list unknown OCTO bits in `restore` and `diff` ([#165](https://github.com/sknowledge1/Coldplate/pull/165), [#176](https://github.com/sknowledge1/Coldplate/pull/176), [#178](https://github.com/sknowledge1/Coldplate/pull/178))
- Show the D5 NEXT's alarm word, farbwerk 360 offsets and high flow NEXT's second flow ([#163](https://github.com/sknowledge1/Coldplate/pull/163), [#171](https://github.com/sknowledge1/Coldplate/pull/171), [#160](https://github.com/sknowledge1/Coldplate/pull/160))
- Warn in `quadro set`, `restore --apply` and `quadro status` when an aquaero is on USB ([#173](https://github.com/sknowledge1/Coldplate/pull/173))
- Name in `probe` each driver's Linux release, what its pwm files set, and unloading it ([#156](https://github.com/sknowledge1/Coldplate/pull/156), [#157](https://github.com/sknowledge1/Coldplate/pull/157), [#102](https://github.com/sknowledge1/Coldplate/pull/102), [#158](https://github.com/sknowledge1/Coldplate/pull/158))

### Fixed

- Copy and paste in the Flatpak on KDE Plasma Wayland ([#123](https://github.com/sknowledge1/Coldplate/pull/123))
- Read kernel flows in l/h and kernel temperatures below 0 °C right ([#149](https://github.com/sknowledge1/Coldplate/pull/149), [#148](https://github.com/sknowledge1/Coldplate/pull/148))
- Load a `--config` file from the older settings folder after the move, not defaults ([#115](https://github.com/sknowledge1/Coldplate/pull/115))
- Note a refused shutdown, restart, suspend or hibernate as an Error in the event log ([#118](https://github.com/sknowledge1/Coldplate/pull/118))
- Name the command that gives an output back after `aquaero speed` with the flag it needs ([#175](https://github.com/sknowledge1/Coldplate/pull/175))
- Bound page numbers out of range; leave out and count drawings that cannot be drawn ([#128](https://github.com/sknowledge1/Coldplate/pull/128), [#110](https://github.com/sknowledge1/Coldplate/pull/110), [#111](https://github.com/sknowledge1/Coldplate/pull/111), [#127](https://github.com/sknowledge1/Coldplate/pull/127))
- Report a password prompt closed on KDE as closed, not as refused access ([#117](https://github.com/sknowledge1/Coldplate/pull/117))
- Name the chosen folder in Export Data messages in the Flatpak ([#121](https://github.com/sknowledge1/Coldplate/pull/121))
- Give each package its own GNOME tray note; name the window switcher in the icon note ([#119](https://github.com/sknowledge1/Coldplate/pull/119), [#120](https://github.com/sknowledge1/Coldplate/pull/120))
- Draw the window whole on an X11 display without a window manager ([#105](https://github.com/sknowledge1/Coldplate/pull/105))
- Blame udev in `probe` only for a permission error; refuse an empty udev `--group` ([#100](https://github.com/sknowledge1/Coldplate/pull/100), [#114](https://github.com/sknowledge1/Coldplate/pull/114), [#113](https://github.com/sknowledge1/Coldplate/pull/113))
- Offer the service's Time values in the demo ([#124](https://github.com/sknowledge1/Coldplate/pull/124))

## [0.4.0] - 2026-12-05

_Settings move to `Coldplate` in the documents folder at the first start, and a version before 0.4.0 then starts without them._

### Changed

- **Breaking:** Move settings, passwords, profiles and logs to `Coldplate` in the documents folder ([#76](https://github.com/sknowledge1/Coldplate/pull/76), [#77](https://github.com/sknowledge1/Coldplate/pull/77), [#78](https://github.com/sknowledge1/Coldplate/pull/78))
- **Breaking:** Mark a fan with "pump" in its name as a pump; `coldplatectl` then asks for `--force` ([`c9846e1`](https://github.com/sknowledge1/Coldplate/commit/c9846e1), [`f0ef497`](https://github.com/sknowledge1/Coldplate/commit/f0ef497))
- **Breaking:** Require `--alarm-now`, `--unrecorded`, `--unknown-bytes` or `--force` for risky CLI writes ([`243acb7`](https://github.com/sknowledge1/Coldplate/commit/243acb7), [`b4b29f6`](https://github.com/sknowledge1/Coldplate/commit/b4b29f6), [`0d984be`](https://github.com/sknowledge1/Coldplate/commit/0d984be))
- Hide the desktop's title bar by default; Settings → Design brings it back ([#26](https://github.com/sknowledge1/Coldplate/pull/26), [#71](https://github.com/sknowledge1/Coldplate/pull/71))
- Listen to the OCTO first; send nothing below firmware 1000 and no override below 1017 ([`b4b29f6`](https://github.com/sknowledge1/Coldplate/commit/b4b29f6), [`8e7d2e4`](https://github.com/sknowledge1/Coldplate/commit/8e7d2e4))
- Hold alert actions after every service start, and a shutdown until its values are read ([`8e7d2e4`](https://github.com/sknowledge1/Coldplate/commit/8e7d2e4))
- End the service on a panic and say so at its next start; let systemd restart a hung one ([`f30b720`](https://github.com/sknowledge1/Coldplate/commit/f30b720), [`016c7fa`](https://github.com/sknowledge1/Coldplate/commit/016c7fa), [`b50b8aa`](https://github.com/sknowledge1/Coldplate/commit/b50b8aa))
- Copy a followed fan's limits to its follower; offer a fan's settings to other profiles ([`8785c94`](https://github.com/sknowledge1/Coldplate/commit/8785c94), [`b50b8aa`](https://github.com/sknowledge1/Coldplate/commit/b50b8aa))
- State that screen readers are not supported; every control stays usable by keyboard ([`fdb0440`](https://github.com/sknowledge1/Coldplate/commit/fdb0440))

### Added

- Add a Remote page: an opt-in web page, plain HTTP with a password, for fans and profiles ([#17](https://github.com/sknowledge1/Coldplate/pull/17))
- Ask before a change acts on the signal output at once; add Forget for earlier alarms ([`243acb7`](https://github.com/sknowledge1/Coldplate/commit/243acb7), [`b50b8aa`](https://github.com/sknowledge1/Coldplate/commit/b50b8aa))
- Keep each OCTO's settings as first found, and what `coldplatectl` read before a write ([`b50b8aa`](https://github.com/sknowledge1/Coldplate/commit/b50b8aa), [`0d984be`](https://github.com/sknowledge1/Coldplate/commit/0d984be))
- Add Rate limit and Hysteresis blocks, and a hysteresis and release delay for rules ([`b50b8aa`](https://github.com/sknowledge1/Coldplate/commit/b50b8aa))
- Add `coldplatectl profile`, `input`, `hotkey`, `values`, `service` and `record` ([`b50b8aa`](https://github.com/sknowledge1/Coldplate/commit/b50b8aa), [`c996c2d`](https://github.com/sknowledge1/Coldplate/commit/c996c2d))
- Import and export output actions and virtual sensors, these also for the Windows software ([`9a6376d`](https://github.com/sknowledge1/Coldplate/commit/9a6376d), [`abbe555`](https://github.com/sknowledge1/Coldplate/commit/abbe555), [#37](https://github.com/sknowledge1/Coldplate/pull/37), [#75](https://github.com/sknowledge1/Coldplate/pull/75))
- Edit overview pages and blocks by keyboard; move and zoom the log chart with the keys ([`305c6f7`](https://github.com/sknowledge1/Coldplate/commit/305c6f7))
- Let texts be selected and copied; add "Open Project Page" to Help and ask once for a star ([#25](https://github.com/sknowledge1/Coldplate/pull/25), [#31](https://github.com/sknowledge1/Coldplate/pull/31), [#33](https://github.com/sknowledge1/Coldplate/pull/33))
- Read kernel flow in l/h and LEAKSHIELD pressure in mbar, filed under the device's name ([`b2053ea`](https://github.com/sknowledge1/Coldplate/commit/b2053ea), [`9d3d442`](https://github.com/sknowledge1/Coldplate/commit/9d3d442), [#34](https://github.com/sknowledge1/Coldplate/pull/34), [#35](https://github.com/sknowledge1/Coldplate/pull/35), [#49](https://github.com/sknowledge1/Coldplate/pull/49))
- Warn when a fan can get 0 % or waits to start; offer the flow as a source only while used ([`f0ef497`](https://github.com/sknowledge1/Coldplate/commit/f0ef497), [`b2053ea`](https://github.com/sknowledge1/Coldplate/commit/b2053ea))
- Ask before using another computer's settings; touch no device while the folder is missing ([#74](https://github.com/sknowledge1/Coldplate/pull/74), [#76](https://github.com/sknowledge1/Coldplate/pull/76))
- Ask whose settings stay with both packages installed; offer back those an older one used ([#78](https://github.com/sknowledge1/Coldplate/pull/78), [#79](https://github.com/sknowledge1/Coldplate/pull/79), [#80](https://github.com/sknowledge1/Coldplate/pull/80))

### Fixed

- Write a typed number or name where it was typed; take an `override` back however it ends ([`61de157`](https://github.com/sknowledge1/Coldplate/commit/61de157))
- Let the AppImage's service finish its stop, so the device is told to keep its settings ([#52](https://github.com/sknowledge1/Coldplate/pull/52))
- Keep the password that a mail server may quote at a refused login out of the event log ([#19](https://github.com/sknowledge1/Coldplate/pull/19))
- Count a computer sensor reading older than 10 s as missing; leave a slow NVIDIA card out ([`c169d62`](https://github.com/sknowledge1/Coldplate/commit/c169d62), [#36](https://github.com/sknowledge1/Coldplate/pull/36))

## [0.3.1] - 2026-12-02

### Added

- Add `coldplatectl aquaero dump`: both reports as hex, serial number zeroed ([`076cc4b`](https://github.com/sknowledge1/Coldplate/commit/076cc4b), [#13](https://github.com/sknowledge1/Coldplate/issues/13))

### Fixed

- Say in the event log which hotkey was pressed, and word the power actions plainly ([`3dceea2`](https://github.com/sknowledge1/Coldplate/commit/3dceea2))
- Translate the sound names "Success" and "Warning" apart from the alert categories ([`3dceea2`](https://github.com/sknowledge1/Coldplate/commit/3dceea2))

## [0.3.0] - 2026-12-02

### Changed

- Redraw the window, overview, Automation and tray icons in one style ([`495c166`](https://github.com/sknowledge1/Coldplate/commit/495c166))
- Rename the design's "Automatic" to "Follow the system" ([`8edaae4`](https://github.com/sknowledge1/Coldplate/commit/8edaae4))
- Show the zoom level at the bottom left ([`375917a`](https://github.com/sknowledge1/Coldplate/commit/375917a), [`cf36d08`](https://github.com/sknowledge1/Coldplate/commit/cf36d08))
- Write the aquaero's whole 2707-byte settings report, then save it ([`e6fea61`](https://github.com/sknowledge1/Coldplate/commit/e6fea61), [#13](https://github.com/sknowledge1/Coldplate/issues/13))
- Wait 200 ms between control reports, and retry once after a refusal ([`e6fea61`](https://github.com/sknowledge1/Coldplate/commit/e6fea61))

### Added

- Check an update's signature before the AppImage installs it ([#14](https://github.com/sknowledge1/Coldplate/pull/14))
- Keep a copy of settings from a newer Coldplate before saving over them ([#14](https://github.com/sknowledge1/Coldplate/pull/14))
- Add `coldplatectl aquaero speed` to hold an output at a set power ([`e6fea61`](https://github.com/sknowledge1/Coldplate/commit/e6fea61))
- Read more of the QUADRO, D5 NEXT, high flow NEXT and LEAKSHIELD, untested ([`e6fea61`](https://github.com/sknowledge1/Coldplate/commit/e6fea61))
- Recognise the VISION and the aquaero 4 ([`e6fea61`](https://github.com/sknowledge1/Coldplate/commit/e6fea61))
- List other fan control programs in `coldplatectl probe` ([`e6fea61`](https://github.com/sknowledge1/Coldplate/commit/e6fea61))
- Add an opt-in udev rule that gives a group access to the devices ([`e6fea61`](https://github.com/sknowledge1/Coldplate/commit/e6fea61))
- Add a security policy for reporting vulnerabilities privately ([#14](https://github.com/sknowledge1/Coldplate/pull/14))

### Fixed

- Keep the window's size when zooming ([`e6b4df6`](https://github.com/sknowledge1/Coldplate/commit/e6b4df6))
- Let Ctrl with the keypad's 0, + and - zoom too ([`1ff189b`](https://github.com/sknowledge1/Coldplate/commit/1ff189b))
- Make the navigation headings stand out in dark Plasma colour schemes ([`47b0983`](https://github.com/sknowledge1/Coldplate/commit/47b0983))
- Show the copper tray icon in colour again, with the active profile's dot ([`f33628b`](https://github.com/sknowledge1/Coldplate/commit/f33628b))
- Draw chart lines and Automation wires exactly along their areas ([`f871c80`](https://github.com/sknowledge1/Coldplate/commit/f871c80))
- Accept QUADRO and D5 NEXT status reports longer than expected ([`e6fea61`](https://github.com/sknowledge1/Coldplate/commit/e6fea61))
- Find USB sensor chips again after wake and hot-plug ([`e6fea61`](https://github.com/sknowledge1/Coldplate/commit/e6fea61))

## [0.2.0] - 2026-12-02

### Changed

- **Breaking:** Move the tray icon into the service; closing the window only closes it ([#12](https://github.com/sknowledge1/Coldplate/pull/12))
- **Breaking:** Start the Flatpak at login through the Background portal ([#8](https://github.com/sknowledge1/Coldplate/pull/8))
- **Breaking:** Keep the Flatpak's screenshots and exports in its own folder unless one is chosen ([#9](https://github.com/sknowledge1/Coldplate/pull/9))
- Follow the KDE guidelines: title case, only Noto Sans, at the desktop's font size ([`291154b`](https://github.com/sknowledge1/Coldplate/commit/291154b), [`d07694d`](https://github.com/sknowledge1/Coldplate/commit/d07694d))
- Take the Plasma colour scheme, accent colour, high contrast and reduced motion ([`2a4a971`](https://github.com/sknowledge1/Coldplate/commit/2a4a971))
- Look for updates only in the Flatpak from GitHub releases ([#8](https://github.com/sknowledge1/Coldplate/pull/8))
- Shorten the software centre listing and the data source block's texts ([#7](https://github.com/sknowledge1/Coldplate/pull/7), [#8](https://github.com/sknowledge1/Coldplate/pull/8))

### Added

- Add untested `coldplatectl` commands for five more devices ([#7](https://github.com/sknowledge1/Coldplate/pull/7))
- Let an OCTO fan follow the flow sensor, and add more lighting effect settings ([#7](https://github.com/sknowledge1/Coldplate/pull/7))
- Save before sleep and hold alert actions for 15 seconds after wake ([#7](https://github.com/sknowledge1/Coldplate/pull/7))
- Ask for `--force` before `coldplatectl` changes a pump's output ([#7](https://github.com/sknowledge1/Coldplate/pull/7))
- Add an "Allow Access" button that installs the udev rule ([#7](https://github.com/sknowledge1/Coldplate/pull/7))
- Ask which to use when both the AppImage and the Flatpak are installed ([#9](https://github.com/sknowledge1/Coldplate/pull/9))
- Stop cleanly from the desktop's background-app stop button ([#12](https://github.com/sknowledge1/Coldplate/pull/12))
- Zoom with Ctrl and +, -, 0 or the mouse wheel; add KDE's shortcuts ([`77e0658`](https://github.com/sknowledge1/Coldplate/commit/77e0658))
- Make every control usable by keyboard and screen reader ([`37a7302`](https://github.com/sknowledge1/Coldplate/commit/37a7302))
- Remember the window's size, and raise it on a second start ([`def74cc`](https://github.com/sknowledge1/Coldplate/commit/def74cc))
- Ask for attention in the tray while a device alarm is active ([`4b4b29f`](https://github.com/sknowledge1/Coldplate/commit/4b4b29f))
- Translate the desktop entry and listing into German; add a one-colour icon ([`fceb5d3`](https://github.com/sknowledge1/Coldplate/commit/fceb5d3))
- Document what is tested on real hardware in `TESTED.md` ([#7](https://github.com/sknowledge1/Coldplate/pull/7))

### Removed

- **Breaking:** Remove "Start hidden in the tray" and keeping the window in the tray ([#12](https://github.com/sknowledge1/Coldplate/pull/12))

### Fixed

- Refuse an aquaero write when its settings report is not 1025 bytes ([#13](https://github.com/sknowledge1/Coldplate/issues/13))
- Show a window that started hidden on the first click ([#11](https://github.com/sknowledge1/Coldplate/pull/11))

## [0.1.2] - 2026-12-01

### Changed

- Start light when the desktop has no preference, unless its GTK theme is dark ([#6](https://github.com/sknowledge1/Coldplate/pull/6))

### Added

- Let the AppImage update itself from GitHub releases ([#6](https://github.com/sknowledge1/Coldplate/pull/6))
- Add update information and a `.zsync` file for AppImageUpdate ([#6](https://github.com/sknowledge1/Coldplate/pull/6))

## [0.1.1] - 2026-12-01

### Fixed

- Bring the libraries the AppImage's window needs where the system lacks them ([#5](https://github.com/sknowledge1/Coldplate/pull/5))
- Find Aqua Computer devices that Linux gave no hidraw node ([#3](https://github.com/sknowledge1/Coldplate/pull/3))

## [0.1.0] - 2026-11-28

_First release._

[0.11.1]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.11.1
[0.11.0]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.11.0
[0.10.0]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.10.0
[0.9.0]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.9.0
[0.8.0]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.8.0
[0.7.0]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.7.0
[0.6.1]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.6.1
[0.6.0]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.6.0
[0.5.0]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.5.0
[0.4.0]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.4.0
[0.3.1]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.3.1
[0.3.0]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.3.0
[0.2.0]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.2.0
[0.1.2]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.1.2
[0.1.1]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.1.1
[0.1.0]: https://github.com/sknowledge1/Coldplate/releases/tag/v0.1.0
