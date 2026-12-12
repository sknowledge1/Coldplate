# Screen readers

Coldplate does not support screen readers. The window passes roles and names to AT-SPI, but nobody checks what Orca makes of them.

## Why

- Checking it properly needs someone who uses a screen reader every day. The project has no such tester.
- On Linux, Slint and AccessKit drop part of what the window passes on. A value with a unit, such as "42 %", never reaches Orca. A disabled button sounds usable.
- Much of the window is drawn: charts, gauges, the overview editor and the block editor. Making these readable is a project of its own.

Someone relying on a screen reader would hear missing values for their fans and pump. Saying so plainly is better than support that half works.

## What stays

Every control can still be reached with Tab and used with the keyboard.

To share a device report, the [terminal commands](../collect_devices/README.md#terminal)
on Linux and Windows print the report as text.

## Fork it

Coldplate is free software under the GPL, version 3 or later. The owner is happy for anyone to fork it and build screen reader support.

Known gaps to start from:

- Sliders, progress bars and spin boxes with a unit pass no value.
- Chart axis numbers are read as separate labels, and overview charts have no name.
- Some labels are empty.
- The lists on Virtual Sensors, Output Actions and Global Profiles have no list around their items.
