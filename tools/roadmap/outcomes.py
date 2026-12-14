import textwrap


FEATURES = {
    "detected": ("Device detection", "Find the right unit when several devices are connected."),
    "sensor readings": ("Sensor readings", "Spot an unusual reading before adjusting your cooling."),
    "flow sensor setup": ("Flow sensor setup", "Match the flow reading to the sensor fitted in your loop."),
    "fan control": ("Fan control", "Balance noise and cooling as temperatures change."),
    "pump control": ("Pump control", "Choose a pump speed that keeps coolant moving through your loop."),
    "controllers": ("Automatic control", "Choose how an output responds to changes in a sensor reading."),
    "alarms": ("Alarms", "Get a warning when your cooling system needs attention."),
    "rgb lighting": ("Lighting", "Choose colours and effects for the lights on this device."),
    "display": ("Display", "Read the values you need on the device itself."),
    "profiles on device": ("Stored profiles", "Switch between saved setups without redoing each setting."),
    "save to device": ("Saving settings", "Keep your chosen settings when the device restarts."),
    "backup and restore": ("Backup and restore", "Get back to a known setup after a change."),
    "overview page": ("Overview", "See the readings you care about together on one page."),
    "aquabus": ("aquabus connection", "See how this device works with a connected controller."),
    "device-specific functions": ("Model options", "Find the controls available on your particular model."),
}


PLANS = {
    "define model-specific": ("Controls for each model",
                              "See the right outputs, units and limits for your hardware."),
    "share one writer": ("Simultaneous settings changes",
                         "Keep two apps from overwriting each other’s changes to the same controller."),
    "isolate queues": ("Independent device recovery",
                       "Keep one controller’s restart or alarm from disrupting the others."),
    "reverse discovery order": ("Device selection during a save",
                                 "Keep a save on the right device even if the reconnect order changes."),
    "check named flow rates": ("QUADRO flow calibration",
                               "Choose a sensor by name and get the right flow reading."),
    "check aquabus ownership": ("Fan control over aquabus",
                                "Know which device to adjust when a local fan setting has no effect."),
    "verify windows backup": ("OCTO and QUADRO backup compatibility",
                              "Spot an incompatible backup before it can overwrite a profile."),
    "manage other led": ("Lighting effects and inputs",
                         "Choose which lights respond to sound, screen colours or sensor readings."),
    "add device profile switching": ("Switching and restoring profiles",
                                     "Recover one saved setup without changing the others."),
    "verify physical lighting": ("Lighting and sensor feedback",
                                 "Check that the effects and readings in the window match your equipment."),
    "verify controller priority": ("Overlapping lighting effects",
                                   "Understand which effect takes priority when several use the same lights."),
    "create controllers from scratch": ("Custom lighting layouts",
                                        "Choose where each effect starts and ends on a strip."),
    "check accessories": ("Accessory compatibility",
                          "Find out which accessories work with your controller."),
    "verify pump limits": ("D5 NEXT pump limits",
                           "Know how speed limits and a lost sensor reading could affect your pump."),
    "identify the other led": ("Lighting groups",
                               "Choose the timing and input for each group of lights."),
    "add d5 next display": ("D5 NEXT display and profiles",
                            "Choose what appears on the pump and switch between saved setups."),
    "add aquastream ultimate": ("aquastream ULTIMATE controls",
                                "Set pump speed, fan behaviour and warnings in one place."),
    "expose leakshield": ("LEAKSHIELD warnings and modes",
                          "Understand what a leak warning means and which action to take."),
    "simulate missing inputs": ("Cooling when a sensor goes offline",
                                "Check how cooling recovers after a lost reading or conflicting commands."),
    "identify display options": ("aquaero displays and sensor inputs",
                                 "See which displays and extra sensor inputs your model supports."),
    "confirm source assignments": ("aquaero sensor connections",
                                   "Choose the right sensor for each output, including on linked devices."),
    "confirm two-point thresholds": ("aquaero temperature control",
                                     "Understand when a fan switches on and how fast it responds to heat."),
    "edit the temperature at point": ("aquaero curves and outputs",
                                      "Adjust the full fan curve and choose which outputs follow it."),
    "add alarms, actions": ("aquaero alerts and profiles",
                            "Choose how the controller warns you and responds to a problem."),
    "resolve ineffective speed control on firmware 2104": (
        "aquaero speed control on firmware 2104",
        "Understand why a fan might ignore a request to change speed."),
    "separate high flow": ("Flow and level sensor calibration",
                           "Use the calibration that matches the sensor installed in your loop."),
    "match farbwerk": ("farbwerk, VISION and AMPINEL options",
                       "See the display and lighting options that match your device."),
    "check poweradjust editions": ("Older pump and fan controllers",
                                   "Identify the controls available on your edition of the device."),
    "map aquaduct": ("aquaduct models and outputs",
                     "Find the right output on your generation of aquaduct."),
    "verify grouped variants": ("Older device names",
                                "Recognise your model even if it was sold under another name."),
    "exercise global profiles": ("Profiles after a restart",
                                 "Check which profile takes effect when a sensor is missing at startup."),
    "verify old pages": ("Older backups and saved pages",
                         "Keep restored settings and readings linked to the right device after an upgrade."),
}


def clean(value):
    return " ".join(value.split()) if isinstance(value, str) else ""


def describe(task):
    title = clean(task.get("title")).rstrip(".")
    area = clean(task.get("area"))
    product = clean(task.get("product"))
    benefit = ""
    if area and (product or task.get("kind") == "feature"):
        label, benefit = FEATURES.get(area.casefold(), (area, ""))
        title = f"{product} · {label}" if product else title or label
    elif task.get("kind") == "plan":
        folded = title.casefold()
        for prefix, outcome in PLANS.items():
            if folded == prefix or folded.startswith((prefix + " ", prefix + ".", prefix + ",")):
                title, benefit = outcome
                break
    benefit = clean(task.get("benefit")) or benefit or "See what still needs checking before relying on this change."
    title = title or product or "Roadmap task"
    short = textwrap.shorten(title, width=76, placeholder="…")
    return (title[:75] + "…" if short == "…" else short), benefit
