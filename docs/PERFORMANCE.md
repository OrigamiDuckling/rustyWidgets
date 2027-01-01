# Windows release measurements

Historical results for version 0.1.2. These figures do not measure the changed glass defaults in 0.1.6. Run on 2026-12-31. Windows x64, two monitors, 12 logical processors, Rust 1.101.0, static MSVC build. All four test processes exited with status 0. See [raw reports](benchmarks.json).

| Mode | Seconds sampled | CPU, machine | CPU, one core | Mean working set MiB | Max sampled MiB | Mean private MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| idle | 15.1 | 0.000% | 0.000% | 42.35 | 42.36 | 51.23 |
| active | 15.1 | 0.327% | 3.926% | 76.30 | 76.59 | 77.34 |
| multi | 15.1 | 0.181% | 2.171% | 76.90 | 77.14 | 77.85 |
| ui | 15.1 | 0.510% | 6.115% | 84.86 | 85.94 | 92.15 |

- **idle** hides the manager and opens zero widgets. Test profiles do not register the tray icon. This measures the resident process with no live desktop items.
- **active** hides the manager and opens ten windows with default placement on the primary display.
- **multi** positions the same ten windows across two monitor origins. Occlusion, audio activity and desktop changes vary between runs. This is not a controlled comparison of monitor cost.
- **ui** shows the manager with the ten widgets. The engine reported Starting at the end of the UI run. Foreground drawing continued. No live glass frames were acquired. None of the rows establish CPU or GPU cost with live capture.

The ten widgets were Clock, CPU, Memory, Download, Graphics, Audio, Now playing, Temperature and the public illustro Clock and System. The Windows worker reported memory, GPU, temperature and audio readings in active modes. Sensor availability does not validate accuracy. Per-process GPU utilization and VRAM use were not measured.

Each mode used one independent 20-second test with a 3-second startup allowance, then 15 nominal one-second samples. The script divides process CPU time consumed in the sample interval by elapsed wall time and then by logical processor count for the machine percentage. It averages WorkingSet64 and PrivateMemorySize64 and records the highest sampled working set. Peak usage between samples is unknown. A near-zero CPU reading may reflect timer granularity. Presentation counters cover the whole process lifetime, including startup. The current probe uses only the two installed illustro skins. It does not recreate the old ten-widget sample. Long-run stability, thermal behavior, GPU and battery cost and comparison to Rainmeter or rustyfiles remain unverified.

## Previous verification of 0.1.6

A 13-second UI probe with two illustro widgets exited normally but reported access denied (0x80070005) for desktop capture. No live frames were captured. Windows also denied desktop ordering. During the 8-second sample the process averaged 0.193% total CPU and 61.44 MiB working set. These measurements cover the fallback path only. The settings snapshot showed 45% frost, 70% tint, 70% refraction, 62% saturation, 10% surface opacity and an 8 px radius.

- 22 application tests and 206 upstream rf-glass library tests passed. The offscreen shader tests are separate from live capture.
- Formatting and Clippy on the app package with warnings denied passed. Vendored dependencies were excluded from the lint gate.
- MSVC DUMPBIN /DEPENDENTS showed Windows system components. No separate Visual C++ redistributable, Lua DLL or Rainmeter DLL appears on the final import list.

## 0.1.8.2

Short Windows working set comparison against 0.1.8.1. One fresh process per mode per version, two monitors, five one-second samples after three seconds of startup. Mean working set includes shared pages and differs from the private working set shown in some Task Manager views.

| Mode | 0.1.8.1 MiB | 0.1.8.2 MiB |
| --- | ---: | ---: |
| Background start, no widgets | 42.75 | 12.32 |
| Background start, illustro Clock and System | 52.61 | 51.50 |
| Manager open with those two widgets | 54.30 | 53.84 |

The probe omits the tray icon. Windows denied desktop ordering and the manager did not report live capture frames. The small differences with widgets could be normal variation. Background startup does not measure memory after closing a previously open manager. Some build and test work overlapped the new run. These figures do not predict another skin's footprint.

## 0.1.9

Windows x64, two monitors, five samples per mode after a three-second startup interval. [Probe output](benchmarks-0.1.9.json). Tests and compilation overlapped part of the run. The same illustro Clock and System setup was used for both releases.

| Mode | 0.1.8.2 working set MiB | 0.1.9 working set MiB | 0.1.9 total CPU |
| --- | ---: | ---: | ---: |
| Background start, no widgets | 12.30 | 12.29 | 0.000% |
| Background start, two widgets | 51.50 | 30.09 | 0.078% |
| Manager open, two widgets | 53.84 | 70.44 | 0.232% |

The software path reduced background memory for these two widgets. With the manager open the process used more memory. CPU samples increased from 0.000% and 0.052% for the previous two-widget and UI runs respectively. Timing granularity limits such short comparisons. Desktop ordering was denied and the UI reported zero glass frames. These tests do not establish faster rendering, lower memory for other skins, or parity with Rainmeter.

## 0.1.9.1

The manager probe with two illustro widgets on two displays exited normally. Its 6.1 s sample reported a 45.35 MiB working set. Windows denied desktop ordering and the engine remained in Starting with zero glass frames. This does not measure live glass performance or verify startup animation. The release test suite passed 24 app tests and 206 engine tests.

## 0.1.9.2

The Windows x64 probe with the manager open on a two-monitor desktop and two active widgets exited normally. Its 6.1 s sample reported a 70.76 MiB working set and 0.086% total CPU. Desktop ordering was denied and no live glass frames were recorded. This short run is not a performance comparison. All 25 application tests and 206 engine tests passed.

## 0.1.9.2.1

The manager probe with two active widgets and two displays exited normally. Over six seconds it measured 70.72 MiB working set and 0.043% total CPU. Screen capture and desktop ordering were denied. No live glass frames were available. All 231 tests passed, including a Windows resize test with three intermediate sizes and a separate check of unchanged window bounds across all six zoom levels.

- Executable size is 4,916,736 bytes. SHA-256 is `7b14c6749f12798661008ef8dd6f3cbbe5895fafac931a8de58a063acb3cdff3`.
