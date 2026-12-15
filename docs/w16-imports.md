# W16Run import inventory

Phase 9 resolves all 83 system imports left after [Phase 8](w16-phase-8.md) in the local English 3.11 sample set of 20 EXEs and three DLLs. The tables below identify each export and its callers. A resolved import means the dispatcher recognizes the call. Device availability, file formats and interprocess behavior still limit what applications can do.

## Reading System Log

In the W16Run tab, select all events to see optional probes. SOL and PROGMAN request `PENWIN!RegisterPenApp`. WRITE also requests `PENWIN!ProcessWriting`. These programs probe for pen input using a null handle. W16Run infers PENWIN from the symbol and reports these as informational when pen input is unavailable. A missing named library reports its basename. An unresolved procedure reports the library or numeric handle and the requested name or ordinal. The address is the guest call site. A missing procedure that is actually invoked stops execution.

## Coverage and remaining limits

| Module | Added | Remaining limits |
| --- | ---: | --- |
| OLECLI | 28 | Task-local objects, private links, clipboard, simple embedded streams and text previews. No external servers, general presentation formats or in-place editing. |
| MMSYSTEM | 15 | Eight RIFF and file/memory stream calls, up to 65535 bytes per stream. Seven wave input calls report invalid handles because capture has no driver. |
| DDEML | 11 | Synchronous conversations and data handles within one guest. No cross-process or asynchronous transactions. |
| NDDEAPI | 9 | Local name validation and availability queries. Four share operations fail because network sharing is unavailable. Dismiss the ClipBook connection error to use the local Clipboard window. |
| SHELL | 8 | Session-local registry, basic associations, environment and NE icons. Registry changes expire on exit. |
| SOUND | 6 | One synthesized voice with a bounded queue. Requires an output device. |
| COMMCTRL | 2 | Basic menu help and bitmap loading. Limited color mapping. |
| TOOLHELP | 2 | Local task registration and debug string notifications only. |
| KEYBOARD | 1 | Key names use a US scan-code map. |
| COMMDLG | 1 | Preset color selection without custom palette editing. |
| **Total** | **83** | **0 unresolved static system imports in this set** |

## Method

Run from the repository root with locally supplied files.

```sh
cargo run -q -p yarixos-w16 --example check -- Shared/*.EXE Shared/*.DLL
```

The 23 files contain 7,618 import records. Count each distinct module and ordinal or name once across the set. The inspector recognizes built-ins and special KERNEL constants. Its remaining 20 references target companion libraries, seven in PBRUSH.DLL and thirteen in RECORDER.DLL. Supply those libraries beside their EXEs. The inventory regression test also links all 20 EXEs with deferred lookup disabled and the local companion DLLs available. No sample binaries are distributed here. Export names come from local NE tables.

Run `cargo test -p yarixos-w16 --lib phase9` for the export and stack checks and functional tests. With local samples, run `cargo test -p yarixos-w16 --tests -- --include-ignored` and, after building the guest, `python3 xtask/tests/w16_log.py --accessories` (also supports `--arch x86_64`).

## By executable

All rows now have zero unresolved system imports. Multiple programs share exports, so the historical counts overlap.

| File | Unresolved before Phase 9 | Companion imports excluded |
| --- | ---: | ---: |
| PACKAGER.EXE | 29 | 0 |
| WRITE.EXE | 27 | 0 |
| CARDFILE.EXE | 26 | 0 |
| CLIPBRD.EXE | 21 | 0 |
| SOUNDREC.EXE | 15 | 0 |
| WINMINE.EXE | 6 | 0 |
| MSHEARTS.EXE | 5 | 0 |
| PROGMAN.EXE | 5 | 0 |
| WINFILE.EXE | 4 | 0 |
| PBRUSH.EXE | 2 | 7 |
| WINMETER.EXE | 2 | 0 |
| CALC.EXE | 0 | 0 |
| CHARMAP.EXE | 0 | 0 |
| CLOCK.EXE | 0 | 0 |
| MPLAYER.EXE | 0 | 0 |
| NOTEPAD.EXE | 0 | 0 |
| RECORDER.EXE | 0 | 13 |
| SOL.EXE | 0 | 0 |
| TERMINAL.EXE | 0 | 0 |
| WINHELP.EXE | 0 | 0 |

## By module

Counts include EXEs only in the reach column. Each row lists every importing file, including DLLs.

### OLECLI (28)

| Ordinal | Export | EXE reach | Importing files |
| ---: | --- | ---: | --- |
| 2 | `OLEDELETE` | 3 | CARDFILE.EXE, PACKAGER.EXE, WRITE.EXE |
| 3 | `OLESAVETOSTREAM` | 3 | CARDFILE.EXE, PACKAGER.EXE, WRITE.EXE |
| 4 | `OLELOADFROMSTREAM` | 3 | CARDFILE.EXE, PACKAGER.EXE, WRITE.EXE |
| 6 | `OLECLONE` | 3 | CARDFILE.EXE, PACKAGER.EXE, WRITE.EXE |
| 13 | `OLECOPYTOCLIPBOARD` | 3 | CARDFILE.EXE, PACKAGER.EXE, WRITE.EXE |
| 14 | `OLEQUERYTYPE` | 3 | CARDFILE.EXE, PACKAGER.EXE, WRITE.EXE |
| 15 | `OLESETHOSTNAMES` | 3 | CARDFILE.EXE, PACKAGER.EXE, WRITE.EXE |
| 18 | `OLEQUERYBOUNDS` | 3 | CARDFILE.EXE, PACKAGER.EXE, WRITE.EXE |
| 19 | `OLEDRAW` | 3 | CARDFILE.EXE, PACKAGER.EXE, WRITE.EXE |
| 20 | `OLEQUERYOPEN` | 3 | CARDFILE.EXE, PACKAGER.EXE, WRITE.EXE |
| 21 | `OLEACTIVATE` | 3 | CARDFILE.EXE, PACKAGER.EXE, WRITE.EXE |
| 22 | `OLEUPDATE` | 3 | CARDFILE.EXE, PACKAGER.EXE, WRITE.EXE |
| 25 | `OLESETLINKUPDATEOPTIONS` | 3 | CARDFILE.EXE, PACKAGER.EXE, WRITE.EXE |
| 27 | `OLECLOSE` | 3 | CARDFILE.EXE, PACKAGER.EXE, WRITE.EXE |
| 29 | `OLESETDATA` | 3 | CARDFILE.EXE, PACKAGER.EXE, WRITE.EXE |
| 32 | `OLEOBJECTCONVERT` | 3 | CARDFILE.EXE, PACKAGER.EXE, WRITE.EXE |
| 35 | `OLEQUERYRELEASESTATUS` | 3 | CARDFILE.EXE, PACKAGER.EXE, WRITE.EXE |
| 36 | `OLEQUERYRELEASEERROR` | 3 | CARDFILE.EXE, PACKAGER.EXE, WRITE.EXE |
| 37 | `OLEQUERYRELEASEMETHOD` | 3 | CARDFILE.EXE, PACKAGER.EXE, WRITE.EXE |
| 38 | `OLECREATEFROMFILE` | 3 | CARDFILE.EXE, PACKAGER.EXE, WRITE.EXE |
| 39 | `OLECREATELINKFROMFILE` | 3 | CARDFILE.EXE, PACKAGER.EXE, WRITE.EXE |
| 40 | `OLERELEASE` | 3 | CARDFILE.EXE, PACKAGER.EXE, WRITE.EXE |
| 23 | `OLERECONNECT` | 2 | CARDFILE.EXE, PACKAGER.EXE |
| 34 | `OLECREATE` | 2 | CARDFILE.EXE, WRITE.EXE |
| 46 | `OLERENAME` | 2 | CARDFILE.EXE, PACKAGER.EXE |
| 16 | `OLESETTARGETDEVICE` | 1 | WRITE.EXE |
| 26 | `OLEENUMFORMATS` | 1 | WRITE.EXE |
| 56 | `OLEQUERYSIZE` | 1 | WRITE.EXE |

### MMSYSTEM (15)

| Ordinal | Export | EXE reach | Importing files |
| ---: | --- | ---: | --- |
| 505 | `WAVEINCLOSE` | 1 | SOUNDREC.EXE |
| 506 | `WAVEINPREPAREHEADER` | 1 | SOUNDREC.EXE |
| 507 | `WAVEINUNPREPAREHEADER` | 1 | SOUNDREC.EXE |
| 508 | `WAVEINADDBUFFER` | 1 | SOUNDREC.EXE |
| 509 | `WAVEINSTART` | 1 | SOUNDREC.EXE |
| 511 | `WAVEINRESET` | 1 | SOUNDREC.EXE |
| 512 | `WAVEINGETPOSITION` | 1 | SOUNDREC.EXE |
| 1210 | `MMIOOPEN` | 1 | SOUNDREC.EXE |
| 1211 | `MMIOCLOSE` | 1 | SOUNDREC.EXE |
| 1212 | `MMIOREAD` | 1 | SOUNDREC.EXE |
| 1213 | `MMIOWRITE` | 1 | SOUNDREC.EXE |
| 1215 | `MMIOGETINFO` | 1 | SOUNDREC.EXE |
| 1223 | `MMIODESCEND` | 1 | SOUNDREC.EXE |
| 1224 | `MMIOASCEND` | 1 | SOUNDREC.EXE |
| 1225 | `MMIOCREATECHUNK` | 1 | SOUNDREC.EXE |

### SHELL (8)

| Ordinal | Export | EXE reach | Importing files |
| ---: | --- | ---: | --- |
| 3 | `REGCLOSEKEY` | 5 | CARDFILE.EXE, PACKAGER.EXE, PBRUSH.EXE, WINFILE.EXE, WRITE.EXE |
| 34 | `EXTRACTICON` | 2 | PACKAGER.EXE, PROGMAN.EXE |
| 36 | `EXTRACTASSOCIATEDICON` | 2 | PACKAGER.EXE, PROGMAN.EXE |
| 2 | `REGCREATEKEY` | 1 | PBRUSH.EXE |
| 4 | `REGDELETEKEY` | 1 | WINFILE.EXE |
| 21 | `FINDEXECUTABLE` | 1 | PROGMAN.EXE |
| 38 | `FINDENVIRONMENTSTRING` | 1 | WINFILE.EXE |
| 39 | `INTERNALEXTRACTICON` | 1 | PROGMAN.EXE |

### DDEML (11)

| Ordinal | Export | EXE reach | Importing files |
| ---: | --- | ---: | --- |
| 7 | `DDECONNECT` | 2 | CLIPBRD.EXE, MSHEARTS.EXE |
| 8 | `DDEDISCONNECT` | 2 | CLIPBRD.EXE, MSHEARTS.EXE |
| 11 | `DDECLIENTTRANSACTION` | 2 | CLIPBRD.EXE, MSHEARTS.EXE |
| 14 | `DDECREATEDATAHANDLE` | 2 | MSHEARTS.EXE, WINMETER.EXE |
| 16 | `DDEGETDATA` | 2 | CLIPBRD.EXE, MSHEARTS.EXE |
| 9 | `DDEQUERYCONVINFO` | 1 | CLIPBRD.EXE |
| 10 | `DDESETUSERHANDLE` | 1 | CLIPBRD.EXE |
| 17 | `DDEACCESSDATA` | 1 | CLIPBRD.EXE |
| 18 | `DDEUNACCESSDATA` | 1 | CLIPBRD.EXE |
| 19 | `DDEFREEDATAHANDLE` | 1 | CLIPBRD.EXE |
| 24 | `DDEKEEPSTRINGHANDLE` | 1 | CLIPBRD.EXE |

### NDDEAPI (9)

| Ordinal | Export | EXE reach | Importing files |
| ---: | --- | ---: | --- |
| 100 | `NDDESHAREADD` | 1 | CLIPBRD.EXE |
| 101 | `NDDESHAREDEL` | 1 | CLIPBRD.EXE |
| 103 | `NDDESHAREGETINFO` | 1 | CLIPBRD.EXE |
| 104 | `NDDESHARESETINFO` | 1 | CLIPBRD.EXE |
| 109 | `NDDEISVALIDSHARENAME` | 1 | CLIPBRD.EXE |
| 110 | `NDDEISVALIDPASSWORD` | 1 | CLIPBRD.EXE |
| 111 | `NDDEISVALIDTOPIC` | 1 | CLIPBRD.EXE |
| 114 | `NDDEGETWINDOW` | 1 | CLIPBRD.EXE |
| 115 | `NDDEISSHARINGALLOWED` | 1 | CLIPBRD.EXE |

### SOUND (6)

| Ordinal | Export | EXE reach | Importing files |
| ---: | --- | ---: | --- |
| 1 | `OPENSOUND` | 1 | WINMINE.EXE |
| 2 | `CLOSESOUND` | 1 | WINMINE.EXE |
| 4 | `SETVOICENOTE` | 1 | WINMINE.EXE |
| 5 | `SETVOICEACCENT` | 1 | WINMINE.EXE |
| 9 | `STARTSOUND` | 1 | WINMINE.EXE |
| 10 | `STOPSOUND` | 1 | WINMINE.EXE |

### COMMCTRL (2)

| Ordinal | Export | EXE reach | Importing files |
| ---: | --- | ---: | --- |
| 2 | `MENUHELP` | 2 | CLIPBRD.EXE, WINFILE.EXE |
| 8 | `CREATEMAPPEDBITMAP` | 1 | CLIPBRD.EXE |

### TOOLHELP (2)

| Ordinal | Export | EXE reach | Importing files |
| ---: | --- | ---: | --- |
| 73 | `NOTIFYREGISTER` | 1 | PACKAGER.EXE |
| 74 | `NOTIFYUNREGISTER` | 1 | PACKAGER.EXE |

### KEYBOARD (1)

| Ordinal | Export | EXE reach | Importing files |
| ---: | --- | ---: | --- |
| 133 | `GETKEYNAMETEXT` | 1 | PROGMAN.EXE |

### COMMDLG (1)

| Ordinal | Export | EXE reach | Importing files |
| ---: | --- | ---: | --- |
| 5 | `CHOOSECOLOR` | 1 | WINMETER.EXE |
