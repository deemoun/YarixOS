//! W16Run: bounded NE loader and portable execution core.
#![no_std]
extern crate alloc;
use alloc::{vec, vec::Vec};
mod cpu;
mod dll;
pub mod help;
pub mod icon;
pub mod mdi;
pub mod package;
pub mod presentation;
pub mod version;
pub use cpu::{Control, ControlKind, Draw, FontEffects, Frame, Host, Input, Template};

type Result<T> = core::result::Result<T, Error>;
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Dos(u16),
    Exit(u16),
    Truncated,
    Format,
    UnsupportedSegment,
    LibraryInit,
    Limit,
    Selector,
    Fixup,
    Import {
        module: usize,
        ordinal: Option<u16>,
    },
    MissingCall {
        module: Vec<u8>,
        ordinal: u16,
        name: Vec<u8>,
    },
    Opcode(u8),
    Divide,
    Stack,
    Address,
    UnsupportedDialog,
    Budget,
    UnsupportedWindow,
    Callback,
}

fn word(b: &[u8], i: usize) -> Result<u16> {
    let s = b
        .get(i..)
        .and_then(|s| s.first_chunk::<2>())
        .ok_or(Error::Truncated)?;
    Ok(u16::from_le_bytes(*s))
}
fn name(b: &[u8], i: usize) -> Result<&[u8]> {
    let n = *b.get(i).ok_or(Error::Truncated)? as usize;
    b.get(i + 1..i + 1 + n).ok_or(Error::Truncated)
}
fn index(n: u16, count: usize) -> Result<usize> {
    let i = n.wrapping_sub(1) as usize;
    if i < count {
        Ok(i)
    } else {
        Err(Error::Selector)
    }
}
// LDT, RPL 3. Reserve a distinct virtual selector for API dispatch.
fn selector(i: usize) -> u16 {
    ((i as u16 + 1) << 3) | 7
}
const GATE: u16 = 0xfff7;

// Ordinal/signature subset adapted from MullionOS/mullion spec/{kernel,user}.spec.
// See ../MULLION-LICENSE. Offsets are local dispatch IDs, never host pointers.
#[derive(Clone, Copy)]
enum Api {
    OleDelete,
    OleSaveToStream,
    OleLoadFromStream,
    OleClone,
    OleCopyToClipboard,
    OleQueryType,
    OleSetHostNames,
    OleQueryBounds,
    OleDraw,
    OleQueryOpen,
    OleActivate,
    OleUpdate,
    OleSetLinkUpdateOptions,
    OleClose,
    OleSetData,
    OleObjectConvert,
    OleQueryReleaseStatus,
    OleQueryReleaseError,
    OleQueryReleaseMethod,
    OleCreateFromFile,
    OleCreateLinkFromFile,
    OleRelease,
    OleReconnect,
    OleCreate,
    OleRename,
    OleSetTargetDevice,
    OleEnumFormats,
    OleQuerySize,
    WaveInClose,
    WaveInPrepareHeader,
    WaveInUnprepareHeader,
    WaveInAddBuffer,
    WaveInStart,
    WaveInReset,
    WaveInGetPosition,
    MmioOpen,
    MmioClose,
    MmioRead,
    MmioWrite,
    MmioGetInfo,
    MmioDescend,
    MmioAscend,
    MmioCreateChunk,
    RegCloseKey,
    ExtractIcon,
    ExtractAssociatedIcon,
    RegCreateKey,
    RegDeleteKey,
    FindExecutable,
    FindEnvironmentString,
    InternalExtractIcon,
    DdeConnect,
    DdeDisconnect,
    DdeClientTransaction,
    DdeCreateDataHandle,
    DdeGetData,
    DdeQueryConvInfo,
    DdeSetUserHandle,
    DdeAccessData,
    DdeUnaccessData,
    DdeFreeDataHandle,
    DdeKeepStringHandle,
    NddeShareAdd,
    NddeShareDel,
    NddeShareGetInfo,
    NddeShareSetInfo,
    NddeIsValidShareName,
    NddeIsValidPassword,
    NddeIsValidTopic,
    NddeGetWindow,
    NddeIsSharingAllowed,
    OpenSound,
    CloseSound,
    SetVoiceNote,
    SetVoiceAccent,
    StartSound,
    StopSound,
    MenuHelp,
    CreateMappedBitmap,
    NotifyRegister,
    NotifyUnregister,
    GetKeyNameText,
    ChooseColor,
    GetScrollRange,
    GrayString,
    DlgDirList,
    FlashWindow,
    DlgDirSelect,
    InvalidateRgn,
    GetMenuString,
    TabbedTextOut,
    OpenComm,
    SetCommState,
    GetCommState,
    GetCommError,
    WriteComm,
    CloseComm,
    FlushComm,
    GetKeyboardState,
    SetKeyboardState,
    GetDlgCtrlID,
    DragObject,
    WindowFromPoint,
    ChildWindowFromPoint,
    GetMessageTime,
    CallMsgFilter,
    GetClipboardFormatName,
    SetClipboardViewer,
    ChangeClipboardChain,
    CreateMenu,
    HiliteMenuItem,
    ReadComm,
    SetCommEventMask,
    SetCommBreak,
    ClearCommBreak,
    EscapeCommFunction,
    DialogBoxIndirect,
    CreateDialogIndirect,
    GetNextDlgTabItem,
    ScrollWindowEx,
    CopyIcon,
    GetInternalIconHeader,
    TrackPopupMenu,
    LoadIconHandler,
    DumpIcon,
    CalcChildScroll,
    WNetErrorText,
    WNetBrowseDialog,
    WNetAddConnection,
    WNetCancelConnection,
    WNetRestoreConnection,
    WNetConnectDialog,
    WNetDisconnectDialog,
    WNetConnectionDialog,
    WNetPropertyDialog,
    WNetGetDirectoryType,
    WNetDirectoryNotify,
    WNetGetPropertyText,
    Escape,
    RectVisible,
    PlayMetaFile,
    CombineRgn,
    CreateBitmapIndirect,
    LineDDA,
    SetMetaFileBits,
    CreatePolygonRgn,
    DeleteMetaFile,
    CopyMetaFile,
    EnumMetaFile,
    PlayMetaFileRecord,
    GetCharABCWidths,
    GetTextAlign,
    GetInstanceData,
    WinExec,
    LocalHandle,
    Throw,
    SetSwapAreaSize,
    LocalShrink,
    DirectResAlloc,
    AllocSelector,
    FreeSelector,
    LongPtrAdd,
    GlobalDOSAlloc,
    GlobalDOSFree,
    GetBrushOrg,
    GetBrushOrgEx,
    MapWindowPoints,

    GetBitmapDimension,
    SetBitmapDimension,
    UpdateColors,

    StretchDIBits,
    SetDIBits,
    GetDIBits,

    CreateMetaFile,
    CloseMetaFile,

    OleCreateLinkFromClip,

    OleCreateFromClip,

    InitAtomTable,
    FindAtom,
    AddAtom,
    DeleteAtom,
    GetAtomName,

    FatalExit,
    FatalAppExit,

    CreateCaret,
    DestroyCaret,
    SetCaretPos,
    HideCaret,
    ShowCaret,
    GetCaretPos,
    SetCaretBlinkTime,

    SelectPalette,
    RealizePalette,
    DrawFocusRect,
    DrawIcon,

    Ellipse,
    Polyline,
    ExtFloodFill,
    FloodFill,
    GetPaletteEntries,
    GetNearestPaletteIndex,

    EmptyClipboard,
    SetClipboardData,
    GetClipboardData,
    CountClipboardFormats,

    ScrollDC,
    ScrollWindow,

    GetClassName,
    EnumChildWindows,
    InSendMessage,
    GetCapture,
    GetMessagePos,
    UnionRect,
    EqualRect,

    GetTextFace,

    CloseClipboard,

    EnumClipboardFormats,

    OleQueryLinkFromClip,

    RegEnumKey,

    OleQueryCreateFromClip,

    GetClipboardOwner,

    EnumWindows,

    OleGetData,

    SetTextJustification,

    OleGetLinkUpdateOptions,

    ValidateRect,

    GetUpdateRect,
    GetUpdateRgn,

    SetCursorPos,

    ChooseFont,

    GetCursorPos,
    OpenClipboard,
    ChangeMenu,

    LocalHandleDelta,

    GlobalLRUNewest,
    GlobalLRUOldest,

    GetBitmapBits,
    SetBitmapBits,
    GetROP2,

    LPtoDP,
    DPtoLP,

    ShowScrollBar,

    GetTempDrive,

    SetMapMode,
    SetWindowExt,
    SetViewportExt,

    StretchBlt,

    SetStretchBltMode,
    SetPolyFillMode,

    SetWindowOrg,
    SetViewportOrg,

    MciSendCommand,
    MciSendString,
    MciGetErrorString,

    OleBlockServer,
    OleUnblockServer,

    ClipCursor,

    WaveOutGetDevCaps,
    WaveOutClose,
    WaveOutPrepareHeader,
    WaveOutUnprepareHeader,
    WaveOutWrite,
    WaveOutReset,
    WaveOutGetPosition,
    TimeGetTime,

    ExcludeClipRect,

    IntersectClipRect,

    SaveDC,
    RestoreDC,

    EnumObjects,

    GetDoubleClickTime,

    GlobalWire,
    GlobalUnWire,
    GlobalNotify,

    InsertMenu,
    ModifyMenu,

    LocalCompact,

    WvsPrintf,

    OleRegisterClientDoc,
    OleRevokeClientDoc,
    OleRenameClientDoc,
    OleRevertClientDoc,
    OleSavedClientDoc,
    OleEnumObjects,

    WaveInOpen,
    WaveOutOpen,

    GetTempFileName,

    OleRegisterServerDoc,
    OleRevokeServerDoc,
    OleRenameServerDoc,
    OleRevertServerDoc,
    OleSavedServerDoc,

    DeleteMenu,
    RemoveMenu,

    AuxGetNumDevs,

    MidiOutGetNumDevs,
    MidiInGetNumDevs,

    OleRegisterServer,
    OleRevokeServer,

    DdeGetLastError,

    Polygon,

    FileCDR,

    GetEffectiveClientRect,

    GetMenuState,
    OpenDriver,
    CloseDriver,
    GetMessageExtraInfo,

    WaveOutGetNumDevs,
    WaveInGetNumDevs,
    SndPlaySound,

    GetCaretBlinkTime,
    GetClassInfo,
    IsChild,
    DrawMenuBar,
    IsClipboardFormatAvailable,

    WSecGetAllItems,

    CreateRectRgn,
    SetRectRgn,
    CreateHatchBrush,

    CdtInit,
    CdtDraw,
    CdtDrawExt,
    CdtTerm,
    CdtAnimate,

    EnumTaskWindows,
    UnhookWindowsHook,
    DefHookProc,
    CallWindowProc,

    CreateToolbar,
    CreateStatusWindow,

    CreatePalette,

    GetTopWindow,
    GetNextWindow,

    DrawText,

    GetWindowDC,

    CreateRectRgnIndirect,
    SelectClipRgn,
    GetClipBox,

    MapVirtualKey,

    VkKeyScan,

    GetCharWidth,
    RoundRect,

    EnumFonts,
    EnumFontFamilies,

    GetScrollPos,
    MapDialogRect,
    CheckRadioButton,

    InvertRect,
    FillRgn,
    InvertRgn,
    FrameRect,

    GlobalCompact,

    GetDCOrg,
    PtVisible,

    GetPixel,
    GetSystemPaletteEntries,

    DdeUninitialize,
    DdeCreateStringHandle,
    DdeFreeStringHandle,
    DdeNameService,
    DdeCmpStringHandles,
    DdePostAdvise,

    CreatePopupMenu,

    SetBrushOrg,
    UnrealizeObject,

    ScreenToClient,
    DestroyMenu,

    CreateCompatibleBitmap,

    FPmath,

    AdjustWindowRect,

    GetObject,

    Catch,
    AccessResource,

    IntersectRect,
    CreateDialog,
    CreateDialogParam,
    LoadBitmap,

    WNetGetCaps,

    WNetGetConnection,

    RegSetValue,

    FreeResource,

    CreateDC,

    RegOpenKey,
    RegQueryValue,

    CreateWindowEx,

    CreatePatternBrush,
    GetTextMetrics,

    DdeInitialize,

    SetHandleCount,

    RegisterClipboardFormat,

    CreateBitmap,
    CreateFont,
    CreateIC,

    ShellExecute,

    DoEnvironmentSubst,

    SetSysModalWindow,

    GetWindowPlacement,
    SetWindowPlacement,

    RegisterShellHook,

    AnsiToOem,
    OemToAnsi,

    ShowCursor,
    SetRectEmpty,
    CopyRect,
    IsRectEmpty,
    GetClassWord,
    GetClassLong,
    SetClassLong,
    SetClassWord,
    GetWindowWord,
    SetWindowWord,
    GetWindowLong,
    SetWindowLong,

    SetWindowsHook,
    ExitWindows,
    GetKeyState,
    GetWindow,
    IsWindowEnabled,
    EnableWindow,

    GetNumTasks,
    IsRomModule,
    SetErrorMode,
    GetFreeSpace,

    AnsiUpperBuff,
    AnsiLower,
    IsCharAlpha,
    IsCharAlphaNumeric,
    IsCharLower,
    IsCharUpper,
    GlobalAddAtom,
    GlobalDeleteAtom,
    GlobalFindAtom,
    GetActiveWindow,
    DefFrameProc,
    TranslateMDISysAccel,
    DestroyIcon,

    SetMessageQueue,

    GetModuleFileName,

    ExtTextOut,

    OffsetRect,
    InflateRect,
    FillRect,
    SetWindowPos,

    CreateDiscardableBitmap,
    PatBlt,
    SetTextAlign,

    CreateDIBitmap,
    BitBlt,

    CheckMenuItem,
    EnableMenuItem,
    AppendMenu,

    SetCapture,
    ReleaseCapture,
    BringWindowToTop,
    PtInRect,
    ClientToScreen,
    SetMenu,
    IsZoomed,
    GetAsyncKeyState,
    GetDialogBaseUnits,

    CreateCompatibleDC,
    DeleteDC,
    SetROP2,
    GetNearestColor,

    GetDesktopWindow,
    GetLastActivePopup,
    FindWindow,
    DefDlgProc,
    SystemParametersInfo,
    GetWindowRect,
    SetRect,
    GetSystemMenu,

    FindResource,
    LoadResource,
    LockResource,

    GetSysColor,

    WsPrintf,

    ShellAbout,

    FindText,
    PrintDlg,
    CommDlgExtendedError,

    SendDlgItemMessage,

    SetScrollPos,
    SetScrollRange,

    WriteProfileString,
    OpenLegacy,
    GetPrivateProfileString,
    WritePrivateProfileString,
    GetWindowsDirectory,
    GetSystemDirectory,
    GetDriveType,
    CreateDirectory,
    RemoveDirectory,
    GetCurrentDirectory,
    SetCurrentDirectory,

    WinHelp,

    IsIconic,
    MoveWindow,
    SetActiveWindow,
    SetCursor,
    MessageBeep,
    GetMenu,
    AnsiUpper,
    AnsiNext,
    AnsiPrev,

    DefMDIChildProc,
    DragQueryFile,
    DragFinish,
    DragQueryPoint,
    GetFileVersionInfoSize,
    GetFileVersionInfo,
    VerLanguageName,
    VerQueryValue,
    DragAcceptFiles,

    LocalReAlloc,
    GlobalReAlloc,

    CompareString16,

    LockSegment,
    UnlockSegment,
    DOS3Call,
    OutputDebugString,
    IsDBCSLeadByte,

    LocalFlags,
    GlobalHandle,
    GlobalFlags,
    GetModuleUsage,
    Lstrcmp,
    GetTickCount,
    GetCurrentTime,
    GetParent,
    IsWindow,
    IsWindowVisible,
    DialogBox,
    EndDialog,
    GetDlgItem,
    SetDlgItemText,
    GetDlgItemText,
    SetDlgItemInt,
    GetDlgItemInt,
    CheckDlgButton,
    IsDlgButtonChecked,
    InvalidateRect,
    DialogBoxParam,
    Lstrcmpi,
    SetBkColor,
    SetBkMode,
    SetPixel,
    GetBkColor,
    GetBkMode,
    GetDeviceCaps,
    GetTextColor,
    MulDiv,

    DestroyWindow,
    IsDialogMessage,
    GetClientRect,
    LoadIcon,
    LoadCursor,
    GetProfileString,
    RegisterWindowMessage,
    SetDIBitsToDevice,
    SetTextColor,
    CreateFontIndirect,
    GetStockObject,
    GetTextExtent,
    MakeProcInstance,
    FreeProcInstance,
    GetProfileInt,
    Lstrcpy,
    Lstrcat,
    GetPrivateProfileInt,
    GetCurrentTask,
    IsTask,
    Lstrcpyn,
    SeekFile,
    PeekMessage,
    PostMessage,
    SendMessage,
    SetTimer,
    KillTimer,
    GetSystemMetrics,
    LoadMenu,
    GetSubMenu,
    GetMenuItemCount,
    GetMenuCheckMarkDimensions,
    SetMenuItemBitmaps,
    GetMenuItemID,
    LoadAccelerators,
    TranslateAccelerator,
    GetDC,
    ReleaseDC,
    BeginPaint,
    EndPaint,
    GetOpenFileName,
    GetSaveFileName,
    LineTo,
    MoveTo,
    Rectangle,
    TextOut,
    SelectObject,
    CreatePen,
    CreateSolidBrush,
    DeleteObject,
    LocalInit,
    LocalAlloc,
    LocalFree,
    LocalLock,
    LocalUnlock,
    LocalSize,
    GlobalAlloc,
    GlobalFree,
    GlobalLock,
    GlobalUnlock,
    GlobalSize,
    GetModuleHandle,
    GetProcAddress,
    LoadLibrary,
    FreeLibrary,
    InitTask,
    GetWinFlags,
    WaitEvent,
    CloseFile,
    ReadFile,
    CreateFile,
    OpenFile,
    WriteFile,
    Version,
    Length,
    Message,
    LoadString,
    InitApp,
    PostQuitMessage,
    SetFocus,
    GetFocus,
    GetWindowText,
    SetWindowText,
    GetWindowTextLength,
    CreateWindow,
    ShowWindow,
    UnregisterClass,
    RegisterClass,
    DefWindowProc,
    GetMessage,
    TranslateMessage,
    DispatchMessage,
    InterruptRegister,
    InterruptUnregister,
    Yield,
    AllocCSToDSAlias,
    Hmemcpy,
    GetExePtr,
    GetWindowTask,
    GetFreeSystemResources,
    GetCursor,
    IsBadReadPtr,
    IsBadHugeReadPtr,
    IsBadHugeWritePtr,
    IsBadCodePtr,
    IsBadStringPtr,
    IsBadWritePtr,
    AnsiToOemBuff,
    OemToAnsiBuff,
    PrestoChangoSelector,
    GlobalEntryHandle,
    ModuleFindHandle,
    _Hread,
    _Hwrite,
    RemoveProp,
    GetProp,
    SetProp,
    ShowOwnedPopups,
    LockWindowUpdate,
    GetDCEx,
    AnsiLowerBuff,
    MoveToEx,
    GetCurrentPositionEx,
    GetTextExtentPoint,
    GetViewportOrgEx,
    SetViewportExtEx,
    SetViewportOrgEx,
    SetWindowExtEx,
    CreateBrushIndirect,
    CreatePenIndirect,
    GetTabbedTextExtent,
    CreateIcon,
    DestroyCursor,
    UnhookWindowsHookEx,
    GetDosEnvironment,
    WaitMessage,
    GetInputState,
    UpdateWindow,
    RedrawWindow,
}
const API: &[(&[u8], u16, &[u8], Api)] = &[
    (
        b"TOOLHELP",
        75,
        b"INTERRUPTREGISTER",
        Api::InterruptRegister,
    ),
    (
        b"TOOLHELP",
        76,
        b"INTERRUPTUNREGISTER",
        Api::InterruptUnregister,
    ),
    (b"KERNEL", 29, b"YIELD", Api::Yield),
    (b"KERNEL", 170, b"ALLOCCSTODSALIAS", Api::AllocCSToDSAlias),
    (b"KERNEL", 348, b"HMEMCPY", Api::Hmemcpy),
    (b"KERNEL", 133, b"GETEXEPTR", Api::GetExePtr),
    (b"USER", 224, b"GETWINDOWTASK", Api::GetWindowTask),
    (
        b"USER",
        284,
        b"GETFREESYSTEMRESOURCES",
        Api::GetFreeSystemResources,
    ),
    (b"USER", 247, b"GETCURSOR", Api::GetCursor),
    (b"KERNEL", 334, b"ISBADREADPTR", Api::IsBadReadPtr),
    (b"KERNEL", 346, b"ISBADHUGEREADPTR", Api::IsBadHugeReadPtr),
    (b"KERNEL", 347, b"ISBADHUGEWRITEPTR", Api::IsBadHugeWritePtr),
    (b"KERNEL", 336, b"ISBADCODEPTR", Api::IsBadCodePtr),
    (b"KERNEL", 337, b"ISBADSTRINGPTR", Api::IsBadStringPtr),
    (b"KERNEL", 335, b"ISBADWRITEPTR", Api::IsBadWritePtr),
    (b"KEYBOARD", 134, b"ANSITOOEMBUFF", Api::AnsiToOemBuff),
    (b"KEYBOARD", 135, b"OEMTOANSIBUFF", Api::OemToAnsiBuff),
    (
        b"KERNEL",
        177,
        b"PRESTOCHANGOSELECTOR",
        Api::PrestoChangoSelector,
    ),
    (
        b"TOOLHELP",
        54,
        b"GLOBALENTRYHANDLE",
        Api::GlobalEntryHandle,
    ),
    (b"TOOLHELP", 62, b"MODULEFINDHANDLE", Api::ModuleFindHandle),
    (b"KERNEL", 349, b"_HREAD", Api::_Hread),
    (b"KERNEL", 350, b"_HWRITE", Api::_Hwrite),
    (b"USER", 24, b"REMOVEPROP", Api::RemoveProp),
    (b"USER", 25, b"GETPROP", Api::GetProp),
    (b"USER", 26, b"SETPROP", Api::SetProp),
    (b"USER", 265, b"SHOWOWNEDPOPUPS", Api::ShowOwnedPopups),
    (b"USER", 294, b"LOCKWINDOWUPDATE", Api::LockWindowUpdate),
    (b"USER", 359, b"GETDCEX", Api::GetDCEx),
    (b"USER", 438, b"ANSILOWERBUFF", Api::AnsiLowerBuff),
    (b"GDI", 483, b"MOVETOEX", Api::MoveToEx),
    (
        b"GDI",
        470,
        b"GETCURRENTPOSITIONEX",
        Api::GetCurrentPositionEx,
    ),
    (b"GDI", 471, b"GETTEXTEXTENTPOINT", Api::GetTextExtentPoint),
    (b"GDI", 473, b"GETVIEWPORTORGEX", Api::GetViewportOrgEx),
    (b"GDI", 479, b"SETVIEWPORTEXTEX", Api::SetViewportExtEx),
    (b"GDI", 480, b"SETVIEWPORTORGEX", Api::SetViewportOrgEx),
    (b"GDI", 481, b"SETWINDOWEXTEX", Api::SetWindowExtEx),
    (b"GDI", 50, b"CREATEBRUSHINDIRECT", Api::CreateBrushIndirect),
    (b"GDI", 62, b"CREATEPENINDIRECT", Api::CreatePenIndirect),
    (
        b"USER",
        197,
        b"GETTABBEDTEXTEXTENT",
        Api::GetTabbedTextExtent,
    ),
    (b"USER", 407, b"CREATEICON", Api::CreateIcon),
    (b"USER", 458, b"DESTROYCURSOR", Api::DestroyCursor),
    (
        b"USER",
        292,
        b"UNHOOKWINDOWSHOOKEX",
        Api::UnhookWindowsHookEx,
    ),
    (b"KERNEL", 131, b"GETDOSENVIRONMENT", Api::GetDosEnvironment),
    (b"USER", 112, b"WAITMESSAGE", Api::WaitMessage),
    (b"USER", 335, b"GETINPUTSTATE", Api::GetInputState),
    (b"USER", 258, b"MAPWINDOWPOINTS", Api::MapWindowPoints),
    (b"GDI", 469, b"GETBRUSHORGEX", Api::GetBrushOrgEx),
    (b"GDI", 40, b"FILLRGN", Api::FillRgn),
    (b"GDI", 42, b"INVERTRGN", Api::InvertRgn),
    (b"GDI", 149, b"GETBRUSHORG", Api::GetBrushOrg),
    (b"GDI", 162, b"GETBITMAPDIMENSION", Api::GetBitmapDimension),
    (b"GDI", 163, b"SETBITMAPDIMENSION", Api::SetBitmapDimension),
    (b"GDI", 366, b"UPDATECOLORS", Api::UpdateColors),
    (b"GDI", 439, b"STRETCHDIBITS", Api::StretchDIBits),
    (b"GDI", 440, b"SETDIBITS", Api::SetDIBits),
    (b"GDI", 441, b"GETDIBITS", Api::GetDIBits),
    (b"GDI", 125, b"CREATEMETAFILE", Api::CreateMetaFile),
    (b"GDI", 126, b"CLOSEMETAFILE", Api::CloseMetaFile),
    (
        b"OLECLI",
        11,
        b"OLECREATELINKFROMCLIP",
        Api::OleCreateLinkFromClip,
    ),
    (b"OLECLI", 12, b"OLECREATEFROMCLIP", Api::OleCreateFromClip),
    (b"KERNEL", 68, b"INITATOMTABLE", Api::InitAtomTable),
    (b"KERNEL", 69, b"FINDATOM", Api::FindAtom),
    (b"KERNEL", 70, b"ADDATOM", Api::AddAtom),
    (b"KERNEL", 71, b"DELETEATOM", Api::DeleteAtom),
    (b"KERNEL", 72, b"GETATOMNAME", Api::GetAtomName),
    (b"KERNEL", 1, b"FATALEXIT", Api::FatalExit),
    (b"KERNEL", 137, b"FATALAPPEXIT", Api::FatalAppExit),
    (b"USER", 163, b"CREATECARET", Api::CreateCaret),
    (b"USER", 164, b"DESTROYCARET", Api::DestroyCaret),
    (b"USER", 165, b"SETCARETPOS", Api::SetCaretPos),
    (b"USER", 166, b"HIDECARET", Api::HideCaret),
    (b"USER", 167, b"SHOWCARET", Api::ShowCaret),
    (b"USER", 183, b"GETCARETPOS", Api::GetCaretPos),
    (b"USER", 168, b"SETCARETBLINKTIME", Api::SetCaretBlinkTime),
    (b"USER", 282, b"SELECTPALETTE", Api::SelectPalette),
    (b"USER", 283, b"REALIZEPALETTE", Api::RealizePalette),
    (b"USER", 466, b"DRAWFOCUSRECT", Api::DrawFocusRect),
    (b"USER", 84, b"DRAWICON", Api::DrawIcon),
    (b"GDI", 24, b"ELLIPSE", Api::Ellipse),
    (b"GDI", 37, b"POLYLINE", Api::Polyline),
    (b"GDI", 372, b"EXTFLOODFILL", Api::ExtFloodFill),
    (b"GDI", 25, b"FLOODFILL", Api::FloodFill),
    (b"GDI", 363, b"GETPALETTEENTRIES", Api::GetPaletteEntries),
    (
        b"GDI",
        370,
        b"GETNEARESTPALETTEINDEX",
        Api::GetNearestPaletteIndex,
    ),
    (b"USER", 139, b"EMPTYCLIPBOARD", Api::EmptyClipboard),
    (b"USER", 141, b"SETCLIPBOARDDATA", Api::SetClipboardData),
    (b"USER", 142, b"GETCLIPBOARDDATA", Api::GetClipboardData),
    (
        b"USER",
        143,
        b"COUNTCLIPBOARDFORMATS",
        Api::CountClipboardFormats,
    ),
    (b"USER", 221, b"SCROLLDC", Api::ScrollDC),
    (b"USER", 61, b"SCROLLWINDOW", Api::ScrollWindow),
    (b"USER", 58, b"GETCLASSNAME", Api::GetClassName),
    (b"USER", 55, b"ENUMCHILDWINDOWS", Api::EnumChildWindows),
    (b"USER", 192, b"INSENDMESSAGE", Api::InSendMessage),
    (b"USER", 236, b"GETCAPTURE", Api::GetCapture),
    (b"USER", 119, b"GETMESSAGEPOS", Api::GetMessagePos),
    (b"USER", 80, b"UNIONRECT", Api::UnionRect),
    (b"USER", 244, b"EQUALRECT", Api::EqualRect),
    (b"GDI", 92, b"GETTEXTFACE", Api::GetTextFace),
    (b"USER", 138, b"CLOSECLIPBOARD", Api::CloseClipboard),
    (
        b"USER",
        144,
        b"ENUMCLIPBOARDFORMATS",
        Api::EnumClipboardFormats,
    ),
    (
        b"OLECLI",
        9,
        b"OLEQUERYLINKFROMCLIP",
        Api::OleQueryLinkFromClip,
    ),
    (b"SHELL", 7, b"REGENUMKEY", Api::RegEnumKey),
    (
        b"OLECLI",
        10,
        b"OLEQUERYCREATEFROMCLIP",
        Api::OleQueryCreateFromClip,
    ),
    (b"USER", 140, b"GETCLIPBOARDOWNER", Api::GetClipboardOwner),
    (b"USER", 54, b"ENUMWINDOWS", Api::EnumWindows),
    (b"OLECLI", 28, b"OLEGETDATA", Api::OleGetData),
    (
        b"GDI",
        10,
        b"SETTEXTJUSTIFICATION",
        Api::SetTextJustification,
    ),
    (
        b"OLECLI",
        24,
        b"OLEGETLINKUPDATEOPTIONS",
        Api::OleGetLinkUpdateOptions,
    ),
    (b"USER", 127, b"VALIDATERECT", Api::ValidateRect),
    (b"USER", 190, b"GETUPDATERECT", Api::GetUpdateRect),
    (
        b"USER",
        191,
        b"CHILDWINDOWFROMPOINT",
        Api::ChildWindowFromPoint,
    ),
    (b"USER", 237, b"GETUPDATERGN", Api::GetUpdateRgn),
    (b"USER", 70, b"SETCURSORPOS", Api::SetCursorPos),
    (b"COMMDLG", 15, b"CHOOSEFONT", Api::ChooseFont),
    (b"USER", 17, b"GETCURSORPOS", Api::GetCursorPos),
    (b"USER", 137, b"OPENCLIPBOARD", Api::OpenClipboard),
    (b"USER", 153, b"CHANGEMENU", Api::ChangeMenu),
    (b"KERNEL", 310, b"LOCALHANDLEDELTA", Api::LocalHandleDelta),
    (b"KERNEL", 164, b"GLOBALLRUNEWEST", Api::GlobalLRUNewest),
    (b"KERNEL", 163, b"GLOBALLRUOLDEST", Api::GlobalLRUOldest),
    (b"GDI", 74, b"GETBITMAPBITS", Api::GetBitmapBits),
    (b"GDI", 106, b"SETBITMAPBITS", Api::SetBitmapBits),
    (b"GDI", 85, b"GETROP2", Api::GetROP2),
    (b"GDI", 99, b"LPTODP", Api::LPtoDP),
    (b"GDI", 67, b"DPTOLP", Api::DPtoLP),
    (b"USER", 267, b"SHOWSCROLLBAR", Api::ShowScrollBar),
    (b"KERNEL", 92, b"GETTEMPDRIVE", Api::GetTempDrive),
    (b"GDI", 3, b"SETMAPMODE", Api::SetMapMode),
    (b"GDI", 12, b"SETWINDOWEXT", Api::SetWindowExt),
    (b"GDI", 14, b"SETVIEWPORTEXT", Api::SetViewportExt),
    (b"GDI", 35, b"STRETCHBLT", Api::StretchBlt),
    (b"GDI", 7, b"SETSTRETCHBLTMODE", Api::SetStretchBltMode),
    (b"GDI", 6, b"SETPOLYFILLMODE", Api::SetPolyFillMode),
    (b"GDI", 11, b"SETWINDOWORG", Api::SetWindowOrg),
    (b"GDI", 13, b"SETVIEWPORTORG", Api::SetViewportOrg),
    (b"MMSYSTEM", 701, b"MCISENDCOMMAND", Api::MciSendCommand),
    (b"MMSYSTEM", 702, b"MCISENDSTRING", Api::MciSendString),
    (
        b"MMSYSTEM",
        706,
        b"MCIGETERRORSTRING",
        Api::MciGetErrorString,
    ),
    (b"OLESVR", 4, b"OLEBLOCKSERVER", Api::OleBlockServer),
    (b"OLESVR", 5, b"OLEUNBLOCKSERVER", Api::OleUnblockServer),
    (b"USER", 16, b"CLIPCURSOR", Api::ClipCursor),
    (
        b"MMSYSTEM",
        402,
        b"WAVEOUTGETDEVCAPS",
        Api::WaveOutGetDevCaps,
    ),
    (b"MMSYSTEM", 405, b"WAVEOUTCLOSE", Api::WaveOutClose),
    (
        b"MMSYSTEM",
        406,
        b"WAVEOUTPREPAREHEADER",
        Api::WaveOutPrepareHeader,
    ),
    (
        b"MMSYSTEM",
        407,
        b"WAVEOUTUNPREPAREHEADER",
        Api::WaveOutUnprepareHeader,
    ),
    (b"MMSYSTEM", 408, b"WAVEOUTWRITE", Api::WaveOutWrite),
    (b"MMSYSTEM", 411, b"WAVEOUTRESET", Api::WaveOutReset),
    (
        b"MMSYSTEM",
        412,
        b"WAVEOUTGETPOSITION",
        Api::WaveOutGetPosition,
    ),
    (b"MMSYSTEM", 607, b"TIMEGETTIME", Api::TimeGetTime),
    (b"GDI", 21, b"EXCLUDECLIPRECT", Api::ExcludeClipRect),
    (b"GDI", 22, b"INTERSECTCLIPRECT", Api::IntersectClipRect),
    (b"GDI", 30, b"SAVEDC", Api::SaveDC),
    (b"GDI", 39, b"RESTOREDC", Api::RestoreDC),
    (b"GDI", 71, b"ENUMOBJECTS", Api::EnumObjects),
    (b"USER", 21, b"GETDOUBLECLICKTIME", Api::GetDoubleClickTime),
    (b"KERNEL", 111, b"GLOBALWIRE", Api::GlobalWire),
    (b"KERNEL", 112, b"GLOBALUNWIRE", Api::GlobalUnWire),
    (b"KERNEL", 154, b"GLOBALNOTIFY", Api::GlobalNotify),
    (b"USER", 410, b"INSERTMENU", Api::InsertMenu),
    (b"USER", 414, b"MODIFYMENU", Api::ModifyMenu),
    (b"KERNEL", 13, b"LOCALCOMPACT", Api::LocalCompact),
    (b"USER", 421, b"WVSPRINTF", Api::WvsPrintf),
    (
        b"OLECLI",
        41,
        b"OLEREGISTERCLIENTDOC",
        Api::OleRegisterClientDoc,
    ),
    (
        b"OLECLI",
        42,
        b"OLEREVOKECLIENTDOC",
        Api::OleRevokeClientDoc,
    ),
    (
        b"OLECLI",
        43,
        b"OLERENAMECLIENTDOC",
        Api::OleRenameClientDoc,
    ),
    (
        b"OLECLI",
        44,
        b"OLEREVERTCLIENTDOC",
        Api::OleRevertClientDoc,
    ),
    (b"OLECLI", 45, b"OLESAVEDCLIENTDOC", Api::OleSavedClientDoc),
    (b"OLECLI", 47, b"OLEENUMOBJECTS", Api::OleEnumObjects),
    (b"MMSYSTEM", 504, b"WAVEINOPEN", Api::WaveInOpen),
    (b"MMSYSTEM", 404, b"WAVEOUTOPEN", Api::WaveOutOpen),
    (b"KERNEL", 97, b"GETTEMPFILENAME", Api::GetTempFileName),
    (
        b"OLESVR",
        6,
        b"OLEREGISTERSERVERDOC",
        Api::OleRegisterServerDoc,
    ),
    (b"OLESVR", 7, b"OLEREVOKESERVERDOC", Api::OleRevokeServerDoc),
    (b"OLESVR", 8, b"OLERENAMESERVERDOC", Api::OleRenameServerDoc),
    (b"OLESVR", 9, b"OLEREVERTSERVERDOC", Api::OleRevertServerDoc),
    (b"OLESVR", 10, b"OLESAVEDSERVERDOC", Api::OleSavedServerDoc),
    (b"USER", 413, b"DELETEMENU", Api::DeleteMenu),
    (b"USER", 412, b"REMOVEMENU", Api::RemoveMenu),
    (b"MMSYSTEM", 350, b"AUXGETNUMDEVS", Api::AuxGetNumDevs),
    (
        b"MMSYSTEM",
        201,
        b"MIDIOUTGETNUMDEVS",
        Api::MidiOutGetNumDevs,
    ),
    (b"MMSYSTEM", 301, b"MIDIINGETNUMDEVS", Api::MidiInGetNumDevs),
    (b"OLESVR", 2, b"OLEREGISTERSERVER", Api::OleRegisterServer),
    (b"OLESVR", 3, b"OLEREVOKESERVER", Api::OleRevokeServer),
    (b"DDEML", 20, b"DDEGETLASTERROR", Api::DdeGetLastError),
    (b"GDI", 36, b"POLYGON", Api::Polygon),
    (b"KERNEL", 130, b"FILECDR", Api::FileCDR),
    (
        b"COMMCTRL",
        4,
        b"GETEFFECTIVECLIENTRECT",
        Api::GetEffectiveClientRect,
    ),
    (b"USER", 250, b"GETMENUSTATE", Api::GetMenuState),
    (b"USER", 252, b"OPENDRIVER", Api::OpenDriver),
    (b"USER", 253, b"CLOSEDRIVER", Api::CloseDriver),
    (
        b"USER",
        288,
        b"GETMESSAGEEXTRAINFO",
        Api::GetMessageExtraInfo,
    ),
    (
        b"MMSYSTEM",
        401,
        b"WAVEOUTGETNUMDEVS",
        Api::WaveOutGetNumDevs,
    ),
    (b"MMSYSTEM", 501, b"WAVEINGETNUMDEVS", Api::WaveInGetNumDevs),
    (b"MMSYSTEM", 2, b"SNDPLAYSOUND", Api::SndPlaySound),
    (b"USER", 169, b"GETCARETBLINKTIME", Api::GetCaretBlinkTime),
    (b"USER", 404, b"GETCLASSINFO", Api::GetClassInfo),
    (b"USER", 48, b"ISCHILD", Api::IsChild),
    (b"USER", 160, b"DRAWMENUBAR", Api::DrawMenuBar),
    (
        b"USER",
        193,
        b"ISCLIPBOARDFORMATAVAILABLE",
        Api::IsClipboardFormatAvailable,
    ),
    (b"SCONFIG", 12, b"WSECGETALLITEMS", Api::WSecGetAllItems),
    (b"GDI", 64, b"CREATERECTRGN", Api::CreateRectRgn),
    (b"GDI", 172, b"SETRECTRGN", Api::SetRectRgn),
    (b"GDI", 58, b"CREATEHATCHBRUSH", Api::CreateHatchBrush),
    (b"CARDS", 1, b"CDTINIT", Api::CdtInit),
    (b"CARDS", 2, b"CDTDRAW", Api::CdtDraw),
    (b"CARDS", 3, b"CDTDRAWEXT", Api::CdtDrawExt),
    (b"CARDS", 4, b"CDTTERM", Api::CdtTerm),
    (b"CARDS", 5, b"CDTANIMATE", Api::CdtAnimate),
    (b"USER", 225, b"ENUMTASKWINDOWS", Api::EnumTaskWindows),
    (b"USER", 234, b"UNHOOKWINDOWSHOOK", Api::UnhookWindowsHook),
    (b"USER", 235, b"DEFHOOKPROC", Api::DefHookProc),
    (b"USER", 122, b"CALLWINDOWPROC", Api::CallWindowProc),
    (b"COMMCTRL", 7, b"CREATETOOLBAR", Api::CreateToolbar),
    (
        b"COMMCTRL",
        6,
        b"CREATESTATUSWINDOW",
        Api::CreateStatusWindow,
    ),
    (b"GDI", 360, b"CREATEPALETTE", Api::CreatePalette),
    (b"USER", 229, b"GETTOPWINDOW", Api::GetTopWindow),
    (b"USER", 230, b"GETNEXTWINDOW", Api::GetNextWindow),
    (b"USER", 85, b"DRAWTEXT", Api::DrawText),
    (b"USER", 67, b"GETWINDOWDC", Api::GetWindowDC),
    (
        b"GDI",
        65,
        b"CREATERECTRGNINDIRECT",
        Api::CreateRectRgnIndirect,
    ),
    (b"GDI", 44, b"SELECTCLIPRGN", Api::SelectClipRgn),
    (b"GDI", 77, b"GETCLIPBOX", Api::GetClipBox),
    (b"KEYBOARD", 131, b"MAPVIRTUALKEY", Api::MapVirtualKey),
    (b"KEYBOARD", 129, b"VKKEYSCAN", Api::VkKeyScan),
    (b"GDI", 350, b"GETCHARWIDTH", Api::GetCharWidth),
    (b"GDI", 28, b"ROUNDRECT", Api::RoundRect),
    (b"GDI", 70, b"ENUMFONTS", Api::EnumFonts),
    (b"GDI", 330, b"ENUMFONTFAMILIES", Api::EnumFontFamilies),
    (b"USER", 63, b"GETSCROLLPOS", Api::GetScrollPos),
    (b"USER", 103, b"MAPDIALOGRECT", Api::MapDialogRect),
    (b"USER", 96, b"CHECKRADIOBUTTON", Api::CheckRadioButton),
    (b"USER", 82, b"INVERTRECT", Api::InvertRect),
    (b"USER", 83, b"FRAMERECT", Api::FrameRect),
    (b"KERNEL", 25, b"GLOBALCOMPACT", Api::GlobalCompact),
    (b"GDI", 79, b"GETDCORG", Api::GetDCOrg),
    (b"GDI", 103, b"PTVISIBLE", Api::PtVisible),
    (b"GDI", 83, b"GETPIXEL", Api::GetPixel),
    (
        b"GDI",
        375,
        b"GETSYSTEMPALETTEENTRIES",
        Api::GetSystemPaletteEntries,
    ),
    (b"DDEML", 3, b"DDEUNINITIALIZE", Api::DdeUninitialize),
    (
        b"DDEML",
        21,
        b"DDECREATESTRINGHANDLE",
        Api::DdeCreateStringHandle,
    ),
    (
        b"DDEML",
        22,
        b"DDEFREESTRINGHANDLE",
        Api::DdeFreeStringHandle,
    ),
    (b"DDEML", 27, b"DDENAMESERVICE", Api::DdeNameService),
    (
        b"DDEML",
        36,
        b"DDECMPSTRINGHANDLES",
        Api::DdeCmpStringHandles,
    ),
    (b"DDEML", 13, b"DDEPOSTADVISE", Api::DdePostAdvise),
    (b"USER", 415, b"CREATEPOPUPMENU", Api::CreatePopupMenu),
    (b"GDI", 148, b"SETBRUSHORG", Api::SetBrushOrg),
    (b"GDI", 150, b"UNREALIZEOBJECT", Api::UnrealizeObject),
    (b"USER", 29, b"SCREENTOCLIENT", Api::ScreenToClient),
    (b"USER", 152, b"DESTROYMENU", Api::DestroyMenu),
    (
        b"GDI",
        51,
        b"CREATECOMPATIBLEBITMAP",
        Api::CreateCompatibleBitmap,
    ),
    (b"WIN87EM", 1, b"FPMATH", Api::FPmath),
    (b"USER", 102, b"ADJUSTWINDOWRECT", Api::AdjustWindowRect),
    (b"GDI", 82, b"GETOBJECT", Api::GetObject),
    (b"KERNEL", 55, b"CATCH", Api::Catch),
    (b"KERNEL", 64, b"ACCESSRESOURCE", Api::AccessResource),
    (b"USER", 79, b"INTERSECTRECT", Api::IntersectRect),
    (b"USER", 89, b"CREATEDIALOG", Api::CreateDialog),
    (b"USER", 241, b"CREATEDIALOGPARAM", Api::CreateDialogParam),
    (b"USER", 175, b"LOADBITMAP", Api::LoadBitmap),
    (b"USER", 513, b"WNETGETCAPS", Api::WNetGetCaps),
    (b"USER", 512, b"WNETGETCONNECTION", Api::WNetGetConnection),
    (b"SHELL", 5, b"REGSETVALUE", Api::RegSetValue),
    (b"KERNEL", 63, b"FREERESOURCE", Api::FreeResource),
    (b"GDI", 53, b"CREATEDC", Api::CreateDC),
    (b"SHELL", 1, b"REGOPENKEY", Api::RegOpenKey),
    (b"SHELL", 6, b"REGQUERYVALUE", Api::RegQueryValue),
    (b"USER", 452, b"CREATEWINDOWEX", Api::CreateWindowEx),
    (b"GDI", 60, b"CREATEPATTERNBRUSH", Api::CreatePatternBrush),
    (b"GDI", 93, b"GETTEXTMETRICS", Api::GetTextMetrics),
    (b"DDEML", 2, b"DDEINITIALIZE", Api::DdeInitialize),
    (b"KERNEL", 199, b"SETHANDLECOUNT", Api::SetHandleCount),
    (
        b"USER",
        145,
        b"REGISTERCLIPBOARDFORMAT",
        Api::RegisterClipboardFormat,
    ),
    (b"GDI", 48, b"CREATEBITMAP", Api::CreateBitmap),
    (b"GDI", 56, b"CREATEFONT", Api::CreateFont),
    (b"GDI", 153, b"CREATEIC", Api::CreateIC),
    (b"SHELL", 20, b"SHELLEXECUTE", Api::ShellExecute),
    (b"SHELL", 37, b"DOENVIRONMENTSUBST", Api::DoEnvironmentSubst),
    (b"USER", 188, b"SETSYSMODALWINDOW", Api::SetSysModalWindow),
    (b"USER", 370, b"GETWINDOWPLACEMENT", Api::GetWindowPlacement),
    (b"USER", 371, b"SETWINDOWPLACEMENT", Api::SetWindowPlacement),
    (b"SHELL", 102, b"REGISTERSHELLHOOK", Api::RegisterShellHook),
    (b"KEYBOARD", 5, b"ANSITOOEM", Api::AnsiToOem),
    (b"KEYBOARD", 6, b"OEMTOANSI", Api::OemToAnsi),
    (b"USER", 71, b"SHOWCURSOR", Api::ShowCursor),
    (b"USER", 73, b"SETRECTEMPTY", Api::SetRectEmpty),
    (b"USER", 74, b"COPYRECT", Api::CopyRect),
    (b"USER", 75, b"ISRECTEMPTY", Api::IsRectEmpty),
    (b"USER", 129, b"GETCLASSWORD", Api::GetClassWord),
    (b"USER", 131, b"GETCLASSLONG", Api::GetClassLong),
    (b"USER", 132, b"SETCLASSLONG", Api::SetClassLong),
    (b"USER", 130, b"SETCLASSWORD", Api::SetClassWord),
    (b"USER", 133, b"GETWINDOWWORD", Api::GetWindowWord),
    (b"USER", 134, b"SETWINDOWWORD", Api::SetWindowWord),
    (b"USER", 135, b"GETWINDOWLONG", Api::GetWindowLong),
    (b"USER", 136, b"SETWINDOWLONG", Api::SetWindowLong),
    (b"USER", 121, b"SETWINDOWSHOOK", Api::SetWindowsHook),
    (b"USER", 7, b"EXITWINDOWS", Api::ExitWindows),
    (b"USER", 106, b"GETKEYSTATE", Api::GetKeyState),
    (b"USER", 262, b"GETWINDOW", Api::GetWindow),
    (b"USER", 35, b"ISWINDOWENABLED", Api::IsWindowEnabled),
    (b"USER", 34, b"ENABLEWINDOW", Api::EnableWindow),
    (b"KERNEL", 152, b"GETNUMTASKS", Api::GetNumTasks),
    (b"KERNEL", 323, b"ISROMMODULE", Api::IsRomModule),
    (b"KERNEL", 107, b"SETERRORMODE", Api::SetErrorMode),
    (b"KERNEL", 169, b"GETFREESPACE", Api::GetFreeSpace),
    (b"USER", 437, b"ANSIUPPERBUFF", Api::AnsiUpperBuff),
    (b"USER", 432, b"ANSILOWER", Api::AnsiLower),
    (b"USER", 433, b"ISCHARALPHA", Api::IsCharAlpha),
    (b"USER", 434, b"ISCHARALPHANUMERIC", Api::IsCharAlphaNumeric),
    (b"USER", 435, b"ISCHARUPPER", Api::IsCharUpper),
    (b"USER", 436, b"ISCHARLOWER", Api::IsCharLower),
    (b"USER", 268, b"GLOBALADDATOM", Api::GlobalAddAtom),
    (b"USER", 269, b"GLOBALDELETEATOM", Api::GlobalDeleteAtom),
    (b"USER", 270, b"GLOBALFINDATOM", Api::GlobalFindAtom),
    (b"USER", 60, b"GETACTIVEWINDOW", Api::GetActiveWindow),
    (b"USER", 445, b"DEFFRAMEPROC", Api::DefFrameProc),
    (
        b"USER",
        451,
        b"TRANSLATEMDISYSACCEL",
        Api::TranslateMDISysAccel,
    ),
    (b"USER", 457, b"DESTROYICON", Api::DestroyIcon),
    (b"USER", 266, b"SETMESSAGEQUEUE", Api::SetMessageQueue),
    (b"KERNEL", 49, b"GETMODULEFILENAME", Api::GetModuleFileName),
    (b"GDI", 351, b"EXTTEXTOUT", Api::ExtTextOut),
    (b"USER", 77, b"OFFSETRECT", Api::OffsetRect),
    (b"USER", 78, b"INFLATERECT", Api::InflateRect),
    (b"USER", 81, b"FILLRECT", Api::FillRect),
    (b"USER", 232, b"SETWINDOWPOS", Api::SetWindowPos),
    (
        b"GDI",
        156,
        b"CREATEDISCARDABLEBITMAP",
        Api::CreateDiscardableBitmap,
    ),
    (b"GDI", 29, b"PATBLT", Api::PatBlt),
    (b"GDI", 346, b"SETTEXTALIGN", Api::SetTextAlign),
    (b"GDI", 442, b"CREATEDIBITMAP", Api::CreateDIBitmap),
    (b"GDI", 34, b"BITBLT", Api::BitBlt),
    (b"USER", 154, b"CHECKMENUITEM", Api::CheckMenuItem),
    (b"USER", 155, b"ENABLEMENUITEM", Api::EnableMenuItem),
    (b"USER", 411, b"APPENDMENU", Api::AppendMenu),
    (b"USER", 18, b"SETCAPTURE", Api::SetCapture),
    (b"USER", 19, b"RELEASECAPTURE", Api::ReleaseCapture),
    (b"USER", 45, b"BRINGWINDOWTOTOP", Api::BringWindowToTop),
    (b"USER", 76, b"PTINRECT", Api::PtInRect),
    (b"USER", 28, b"CLIENTTOSCREEN", Api::ClientToScreen),
    (b"USER", 158, b"SETMENU", Api::SetMenu),
    (b"USER", 272, b"ISZOOMED", Api::IsZoomed),
    (b"USER", 249, b"GETASYNCKEYSTATE", Api::GetAsyncKeyState),
    (b"USER", 243, b"GETDIALOGBASEUNITS", Api::GetDialogBaseUnits),
    (b"GDI", 52, b"CREATECOMPATIBLEDC", Api::CreateCompatibleDC),
    (b"GDI", 68, b"DELETEDC", Api::DeleteDC),
    (b"GDI", 4, b"SETROP2", Api::SetROP2),
    (b"GDI", 154, b"GETNEARESTCOLOR", Api::GetNearestColor),
    (b"USER", 286, b"GETDESKTOPWINDOW", Api::GetDesktopWindow),
    (b"USER", 287, b"GETLASTACTIVEPOPUP", Api::GetLastActivePopup),
    (b"USER", 50, b"FINDWINDOW", Api::FindWindow),
    (b"USER", 308, b"DEFDLGPROC", Api::DefDlgProc),
    (
        b"USER",
        483,
        b"SYSTEMPARAMETERSINFO",
        Api::SystemParametersInfo,
    ),
    (b"USER", 32, b"GETWINDOWRECT", Api::GetWindowRect),
    (b"USER", 72, b"SETRECT", Api::SetRect),
    (b"USER", 156, b"GETSYSTEMMENU", Api::GetSystemMenu),
    (b"KERNEL", 60, b"FINDRESOURCE", Api::FindResource),
    (b"KERNEL", 61, b"LOADRESOURCE", Api::LoadResource),
    (b"KERNEL", 62, b"LOCKRESOURCE", Api::LockResource),
    (b"USER", 180, b"GETSYSCOLOR", Api::GetSysColor),
    (b"USER", 420, b"WSPRINTF", Api::WsPrintf),
    (b"SHELL", 22, b"SHELLABOUT", Api::ShellAbout),
    (b"COMMDLG", 11, b"FINDTEXT", Api::FindText),
    (b"COMMDLG", 20, b"PRINTDLG", Api::PrintDlg),
    (
        b"COMMDLG",
        26,
        b"COMMDLGEXTENDEDERROR",
        Api::CommDlgExtendedError,
    ),
    (b"USER", 101, b"SENDDLGITEMMESSAGE", Api::SendDlgItemMessage),
    (b"USER", 62, b"SETSCROLLPOS", Api::SetScrollPos),
    (b"USER", 64, b"SETSCROLLRANGE", Api::SetScrollRange),
    (
        b"KERNEL",
        59,
        b"WRITEPROFILESTRING",
        Api::WriteProfileString,
    ),
    (b"KERNEL", 74, b"OPENFILE", Api::OpenLegacy),
    (
        b"KERNEL",
        128,
        b"GETPRIVATEPROFILESTRING",
        Api::GetPrivateProfileString,
    ),
    (
        b"KERNEL",
        129,
        b"WRITEPRIVATEPROFILESTRING",
        Api::WritePrivateProfileString,
    ),
    (
        b"KERNEL",
        134,
        b"GETWINDOWSDIRECTORY",
        Api::GetWindowsDirectory,
    ),
    (
        b"KERNEL",
        135,
        b"GETSYSTEMDIRECTORY",
        Api::GetSystemDirectory,
    ),
    (b"KERNEL", 136, b"GETDRIVETYPE", Api::GetDriveType),
    (b"KERNEL", 144, b"CREATEDIRECTORY", Api::CreateDirectory),
    (b"KERNEL", 145, b"REMOVEDIRECTORY", Api::RemoveDirectory),
    (
        b"KERNEL",
        411,
        b"GETCURRENTDIRECTORY",
        Api::GetCurrentDirectory,
    ),
    (
        b"KERNEL",
        412,
        b"SETCURRENTDIRECTORY",
        Api::SetCurrentDirectory,
    ),
    (b"USER", 171, b"WINHELP", Api::WinHelp),
    (b"USER", 31, b"ISICONIC", Api::IsIconic),
    (b"USER", 56, b"MOVEWINDOW", Api::MoveWindow),
    (b"USER", 59, b"SETACTIVEWINDOW", Api::SetActiveWindow),
    (b"USER", 69, b"SETCURSOR", Api::SetCursor),
    (b"USER", 104, b"MESSAGEBEEP", Api::MessageBeep),
    (b"USER", 157, b"GETMENU", Api::GetMenu),
    (b"USER", 431, b"ANSIUPPER", Api::AnsiUpper),
    (b"USER", 472, b"ANSINEXT", Api::AnsiNext),
    (b"USER", 473, b"ANSIPREV", Api::AnsiPrev),
    (b"SHELL", 9, b"DRAGACCEPTFILES", Api::DragAcceptFiles),
    (b"USER", 447, b"DEFMDICHILDPROC", Api::DefMDIChildProc),
    (b"SHELL", 11, b"DRAGQUERYFILE", Api::DragQueryFile),
    (b"SHELL", 12, b"DRAGFINISH", Api::DragFinish),
    (b"SHELL", 13, b"DRAGQUERYPOINT", Api::DragQueryPoint),
    (
        b"VER",
        6,
        b"GETFILEVERSIONINFOSIZE",
        Api::GetFileVersionInfoSize,
    ),
    (b"VER", 7, b"GETFILEVERSIONINFO", Api::GetFileVersionInfo),
    (b"VER", 10, b"VERLANGUAGENAME", Api::VerLanguageName),
    (b"VER", 11, b"VERQUERYVALUE", Api::VerQueryValue),
    (b"KERNEL", 6, b"LOCALREALLOC", Api::LocalReAlloc),
    (b"KERNEL", 16, b"GLOBALREALLOC", Api::GlobalReAlloc),
    (b"USER", 430, b"LSTRCMP", Api::CompareString16),
    (b"KERNEL", 23, b"LOCKSEGMENT", Api::LockSegment),
    (b"KERNEL", 24, b"UNLOCKSEGMENT", Api::UnlockSegment),
    (b"KERNEL", 102, b"DOS3CALL", Api::DOS3Call),
    (b"KERNEL", 115, b"OUTPUTDEBUGSTRING", Api::OutputDebugString),
    (b"KERNEL", 207, b"ISDBCSLEADBYTE", Api::IsDBCSLeadByte),
    (b"KERNEL", 12, b"LOCALFLAGS", Api::LocalFlags),
    (b"KERNEL", 21, b"GLOBALHANDLE", Api::GlobalHandle),
    (b"KERNEL", 22, b"GLOBALFLAGS", Api::GlobalFlags),
    (b"KERNEL", 48, b"GETMODULEUSAGE", Api::GetModuleUsage),
    (b"KERNEL", 87, b"LSTRCMP", Api::Lstrcmp),
    (b"USER", 13, b"GETTICKCOUNT", Api::GetTickCount),
    (b"USER", 15, b"GETCURRENTTIME", Api::GetCurrentTime),
    (b"USER", 46, b"GETPARENT", Api::GetParent),
    (b"USER", 47, b"ISWINDOW", Api::IsWindow),
    (b"USER", 49, b"ISWINDOWVISIBLE", Api::IsWindowVisible),
    (b"USER", 87, b"DIALOGBOX", Api::DialogBox),
    (b"USER", 88, b"ENDDIALOG", Api::EndDialog),
    (b"USER", 91, b"GETDLGITEM", Api::GetDlgItem),
    (b"USER", 92, b"SETDLGITEMTEXT", Api::SetDlgItemText),
    (b"USER", 93, b"GETDLGITEMTEXT", Api::GetDlgItemText),
    (b"USER", 94, b"SETDLGITEMINT", Api::SetDlgItemInt),
    (b"USER", 95, b"GETDLGITEMINT", Api::GetDlgItemInt),
    (b"USER", 97, b"CHECKDLGBUTTON", Api::CheckDlgButton),
    (b"USER", 98, b"ISDLGBUTTONCHECKED", Api::IsDlgButtonChecked),
    (b"USER", 125, b"INVALIDATERECT", Api::InvalidateRect),
    (b"USER", 239, b"DIALOGBOXPARAM", Api::DialogBoxParam),
    (b"USER", 471, b"LSTRCMPI", Api::Lstrcmpi),
    (b"GDI", 1, b"SETBKCOLOR", Api::SetBkColor),
    (b"GDI", 2, b"SETBKMODE", Api::SetBkMode),
    (b"GDI", 31, b"SETPIXEL", Api::SetPixel),
    (b"GDI", 75, b"GETBKCOLOR", Api::GetBkColor),
    (b"GDI", 76, b"GETBKMODE", Api::GetBkMode),
    (b"GDI", 80, b"GETDEVICECAPS", Api::GetDeviceCaps),
    (b"GDI", 90, b"GETTEXTCOLOR", Api::GetTextColor),
    (b"GDI", 128, b"MULDIV", Api::MulDiv),
    (b"KERNEL", 4, b"LOCALINIT", Api::LocalInit),
    (b"KERNEL", 5, b"LOCALALLOC", Api::LocalAlloc),
    (b"KERNEL", 7, b"LOCALFREE", Api::LocalFree),
    (b"KERNEL", 8, b"LOCALLOCK", Api::LocalLock),
    (b"KERNEL", 9, b"LOCALUNLOCK", Api::LocalUnlock),
    (b"KERNEL", 10, b"LOCALSIZE", Api::LocalSize),
    (b"KERNEL", 15, b"GLOBALALLOC", Api::GlobalAlloc),
    (b"KERNEL", 17, b"GLOBALFREE", Api::GlobalFree),
    (b"KERNEL", 18, b"GLOBALLOCK", Api::GlobalLock),
    (b"KERNEL", 19, b"GLOBALUNLOCK", Api::GlobalUnlock),
    (b"KERNEL", 20, b"GLOBALSIZE", Api::GlobalSize),
    (b"KERNEL", 47, b"GETMODULEHANDLE", Api::GetModuleHandle),
    (b"KERNEL", 50, b"GETPROCADDRESS", Api::GetProcAddress),
    (b"KERNEL", 95, b"LOADLIBRARY", Api::LoadLibrary),
    (b"KERNEL", 96, b"FREELIBRARY", Api::FreeLibrary),
    (b"KERNEL", 91, b"INITTASK", Api::InitTask),
    (b"KERNEL", 132, b"GETWINFLAGS", Api::GetWinFlags),
    (b"KERNEL", 30, b"WAITEVENT", Api::WaitEvent),
    (b"USER", 109, b"PEEKMESSAGE", Api::PeekMessage),
    (b"USER", 110, b"POSTMESSAGE", Api::PostMessage),
    (b"USER", 111, b"SENDMESSAGE", Api::SendMessage),
    (b"USER", 10, b"SETTIMER", Api::SetTimer),
    (b"USER", 12, b"KILLTIMER", Api::KillTimer),
    (b"USER", 179, b"GETSYSTEMMETRICS", Api::GetSystemMetrics),
    (b"USER", 150, b"LOADMENU", Api::LoadMenu),
    (b"USER", 159, b"GETSUBMENU", Api::GetSubMenu),
    (b"USER", 263, b"GETMENUITEMCOUNT", Api::GetMenuItemCount),
    (
        b"USER",
        417,
        b"GETMENUCHECKMARKDIMENSIONS",
        Api::GetMenuCheckMarkDimensions,
    ),
    (b"USER", 418, b"SETMENUITEMBITMAPS", Api::SetMenuItemBitmaps),
    (b"USER", 264, b"GETMENUITEMID", Api::GetMenuItemID),
    (b"USER", 177, b"LOADACCELERATORS", Api::LoadAccelerators),
    (
        b"USER",
        178,
        b"TRANSLATEACCELERATOR",
        Api::TranslateAccelerator,
    ),
    (b"USER", 66, b"GETDC", Api::GetDC),
    (b"USER", 68, b"RELEASEDC", Api::ReleaseDC),
    (b"USER", 39, b"BEGINPAINT", Api::BeginPaint),
    (b"USER", 40, b"ENDPAINT", Api::EndPaint),
    (b"COMMDLG", 1, b"GETOPENFILENAME", Api::GetOpenFileName),
    (b"COMMDLG", 2, b"GETSAVEFILENAME", Api::GetSaveFileName),
    (b"GDI", 19, b"LINETO", Api::LineTo),
    (b"GDI", 20, b"MOVETO", Api::MoveTo),
    (b"GDI", 27, b"RECTANGLE", Api::Rectangle),
    (b"GDI", 33, b"TEXTOUT", Api::TextOut),
    (b"GDI", 45, b"SELECTOBJECT", Api::SelectObject),
    (b"GDI", 61, b"CREATEPEN", Api::CreatePen),
    (b"GDI", 66, b"CREATESOLIDBRUSH", Api::CreateSolidBrush),
    (b"GDI", 69, b"DELETEOBJECT", Api::DeleteObject),
    (
        b"USER",
        118,
        b"REGISTERWINDOWMESSAGE",
        Api::RegisterWindowMessage,
    ),
    (b"KERNEL", 58, b"GETPROFILESTRING", Api::GetProfileString),
    (b"USER", 173, b"LOADCURSOR", Api::LoadCursor),
    (b"USER", 174, b"LOADICON", Api::LoadIcon),
    (b"USER", 33, b"GETCLIENTRECT", Api::GetClientRect),
    (b"USER", 90, b"ISDIALOGMESSAGE", Api::IsDialogMessage),
    (b"USER", 53, b"DESTROYWINDOW", Api::DestroyWindow),
    (b"KERNEL", 51, b"MAKEPROCINSTANCE", Api::MakeProcInstance),
    (b"KERNEL", 52, b"FREEPROCINSTANCE", Api::FreeProcInstance),
    (b"KERNEL", 57, b"GETPROFILEINT", Api::GetProfileInt),
    (b"KERNEL", 88, b"LSTRCPY", Api::Lstrcpy),
    (b"KERNEL", 89, b"LSTRCAT", Api::Lstrcat),
    (
        b"KERNEL",
        127,
        b"GETPRIVATEPROFILEINT",
        Api::GetPrivateProfileInt,
    ),
    (b"KERNEL", 36, b"GETCURRENTTASK", Api::GetCurrentTask),
    (b"KERNEL", 320, b"ISTASK", Api::IsTask),
    (b"KERNEL", 353, b"LSTRCPYN", Api::Lstrcpyn),
    (b"KERNEL", 84, b"_LLSEEK", Api::SeekFile),
    (b"GDI", 443, b"SETDIBITSTODEVICE", Api::SetDIBitsToDevice),
    (b"GDI", 9, b"SETTEXTCOLOR", Api::SetTextColor),
    (b"GDI", 57, b"CREATEFONTINDIRECT", Api::CreateFontIndirect),
    (b"GDI", 87, b"GETSTOCKOBJECT", Api::GetStockObject),
    (b"GDI", 91, b"GETTEXTEXTENT", Api::GetTextExtent),
    (b"KERNEL", 81, b"_LCLOSE", Api::CloseFile),
    (b"KERNEL", 82, b"_LREAD", Api::ReadFile),
    (b"KERNEL", 83, b"_LCREAT", Api::CreateFile),
    (b"KERNEL", 85, b"_LOPEN", Api::OpenFile),
    (b"KERNEL", 86, b"_LWRITE", Api::WriteFile),
    (b"KERNEL", 3, b"GETVERSION", Api::Version),
    (b"KERNEL", 90, b"LSTRLEN", Api::Length),
    (b"USER", 176, b"LOADSTRING", Api::LoadString),
    (b"USER", 5, b"INITAPP", Api::InitApp),
    (b"USER", 6, b"POSTQUITMESSAGE", Api::PostQuitMessage),
    (b"USER", 22, b"SETFOCUS", Api::SetFocus),
    (b"USER", 23, b"GETFOCUS", Api::GetFocus),
    (b"USER", 36, b"GETWINDOWTEXT", Api::GetWindowText),
    (b"USER", 37, b"SETWINDOWTEXT", Api::SetWindowText),
    (
        b"USER",
        38,
        b"GETWINDOWTEXTLENGTH",
        Api::GetWindowTextLength,
    ),
    (b"USER", 41, b"CREATEWINDOW", Api::CreateWindow),
    (b"USER", 42, b"SHOWWINDOW", Api::ShowWindow),
    (b"USER", 403, b"UNREGISTERCLASS", Api::UnregisterClass),
    (b"USER", 57, b"REGISTERCLASS", Api::RegisterClass),
    (b"USER", 107, b"DEFWINDOWPROC", Api::DefWindowProc),
    (b"USER", 108, b"GETMESSAGE", Api::GetMessage),
    (b"USER", 113, b"TRANSLATEMESSAGE", Api::TranslateMessage),
    (b"USER", 114, b"DISPATCHMESSAGE", Api::DispatchMessage),
    (b"USER", 124, b"UPDATEWINDOW", Api::UpdateWindow),
    (b"USER", 290, b"REDRAWWINDOW", Api::RedrawWindow),
    (b"USER", 1, b"MESSAGEBOX", Api::Message),
    (b"OLECLI", 2, b"OLEDELETE", Api::OleDelete),
    (b"OLECLI", 3, b"OLESAVETOSTREAM", Api::OleSaveToStream),
    (b"OLECLI", 4, b"OLELOADFROMSTREAM", Api::OleLoadFromStream),
    (b"OLECLI", 6, b"OLECLONE", Api::OleClone),
    (
        b"OLECLI",
        13,
        b"OLECOPYTOCLIPBOARD",
        Api::OleCopyToClipboard,
    ),
    (b"OLECLI", 14, b"OLEQUERYTYPE", Api::OleQueryType),
    (b"OLECLI", 15, b"OLESETHOSTNAMES", Api::OleSetHostNames),
    (b"OLECLI", 18, b"OLEQUERYBOUNDS", Api::OleQueryBounds),
    (b"OLECLI", 19, b"OLEDRAW", Api::OleDraw),
    (b"OLECLI", 20, b"OLEQUERYOPEN", Api::OleQueryOpen),
    (b"OLECLI", 21, b"OLEACTIVATE", Api::OleActivate),
    (b"OLECLI", 22, b"OLEUPDATE", Api::OleUpdate),
    (
        b"OLECLI",
        25,
        b"OLESETLINKUPDATEOPTIONS",
        Api::OleSetLinkUpdateOptions,
    ),
    (b"OLECLI", 27, b"OLECLOSE", Api::OleClose),
    (b"OLECLI", 29, b"OLESETDATA", Api::OleSetData),
    (b"OLECLI", 32, b"OLEOBJECTCONVERT", Api::OleObjectConvert),
    (
        b"OLECLI",
        35,
        b"OLEQUERYRELEASESTATUS",
        Api::OleQueryReleaseStatus,
    ),
    (
        b"OLECLI",
        36,
        b"OLEQUERYRELEASEERROR",
        Api::OleQueryReleaseError,
    ),
    (
        b"OLECLI",
        37,
        b"OLEQUERYRELEASEMETHOD",
        Api::OleQueryReleaseMethod,
    ),
    (b"OLECLI", 38, b"OLECREATEFROMFILE", Api::OleCreateFromFile),
    (
        b"OLECLI",
        39,
        b"OLECREATELINKFROMFILE",
        Api::OleCreateLinkFromFile,
    ),
    (b"OLECLI", 40, b"OLERELEASE", Api::OleRelease),
    (b"OLECLI", 23, b"OLERECONNECT", Api::OleReconnect),
    (b"OLECLI", 34, b"OLECREATE", Api::OleCreate),
    (b"OLECLI", 46, b"OLERENAME", Api::OleRename),
    (
        b"OLECLI",
        16,
        b"OLESETTARGETDEVICE",
        Api::OleSetTargetDevice,
    ),
    (b"OLECLI", 26, b"OLEENUMFORMATS", Api::OleEnumFormats),
    (b"OLECLI", 56, b"OLEQUERYSIZE", Api::OleQuerySize),
    (b"MMSYSTEM", 505, b"WAVEINCLOSE", Api::WaveInClose),
    (
        b"MMSYSTEM",
        506,
        b"WAVEINPREPAREHEADER",
        Api::WaveInPrepareHeader,
    ),
    (
        b"MMSYSTEM",
        507,
        b"WAVEINUNPREPAREHEADER",
        Api::WaveInUnprepareHeader,
    ),
    (b"MMSYSTEM", 508, b"WAVEINADDBUFFER", Api::WaveInAddBuffer),
    (b"MMSYSTEM", 509, b"WAVEINSTART", Api::WaveInStart),
    (b"MMSYSTEM", 511, b"WAVEINRESET", Api::WaveInReset),
    (
        b"MMSYSTEM",
        512,
        b"WAVEINGETPOSITION",
        Api::WaveInGetPosition,
    ),
    (b"MMSYSTEM", 1210, b"MMIOOPEN", Api::MmioOpen),
    (b"MMSYSTEM", 1211, b"MMIOCLOSE", Api::MmioClose),
    (b"MMSYSTEM", 1212, b"MMIOREAD", Api::MmioRead),
    (b"MMSYSTEM", 1213, b"MMIOWRITE", Api::MmioWrite),
    (b"MMSYSTEM", 1215, b"MMIOGETINFO", Api::MmioGetInfo),
    (b"MMSYSTEM", 1223, b"MMIODESCEND", Api::MmioDescend),
    (b"MMSYSTEM", 1224, b"MMIOASCEND", Api::MmioAscend),
    (b"MMSYSTEM", 1225, b"MMIOCREATECHUNK", Api::MmioCreateChunk),
    (b"SHELL", 3, b"REGCLOSEKEY", Api::RegCloseKey),
    (b"SHELL", 34, b"EXTRACTICON", Api::ExtractIcon),
    (
        b"SHELL",
        36,
        b"EXTRACTASSOCIATEDICON",
        Api::ExtractAssociatedIcon,
    ),
    (b"SHELL", 2, b"REGCREATEKEY", Api::RegCreateKey),
    (b"SHELL", 4, b"REGDELETEKEY", Api::RegDeleteKey),
    (b"SHELL", 21, b"FINDEXECUTABLE", Api::FindExecutable),
    (
        b"SHELL",
        38,
        b"FINDENVIRONMENTSTRING",
        Api::FindEnvironmentString,
    ),
    (
        b"SHELL",
        39,
        b"INTERNALEXTRACTICON",
        Api::InternalExtractIcon,
    ),
    (b"DDEML", 7, b"DDECONNECT", Api::DdeConnect),
    (b"DDEML", 8, b"DDEDISCONNECT", Api::DdeDisconnect),
    (
        b"DDEML",
        11,
        b"DDECLIENTTRANSACTION",
        Api::DdeClientTransaction,
    ),
    (
        b"DDEML",
        14,
        b"DDECREATEDATAHANDLE",
        Api::DdeCreateDataHandle,
    ),
    (b"DDEML", 16, b"DDEGETDATA", Api::DdeGetData),
    (b"DDEML", 9, b"DDEQUERYCONVINFO", Api::DdeQueryConvInfo),
    (b"DDEML", 10, b"DDESETUSERHANDLE", Api::DdeSetUserHandle),
    (b"DDEML", 17, b"DDEACCESSDATA", Api::DdeAccessData),
    (b"DDEML", 18, b"DDEUNACCESSDATA", Api::DdeUnaccessData),
    (b"DDEML", 19, b"DDEFREEDATAHANDLE", Api::DdeFreeDataHandle),
    (
        b"DDEML",
        24,
        b"DDEKEEPSTRINGHANDLE",
        Api::DdeKeepStringHandle,
    ),
    (b"NDDEAPI", 100, b"NDDESHAREADD", Api::NddeShareAdd),
    (b"NDDEAPI", 101, b"NDDESHAREDEL", Api::NddeShareDel),
    (b"NDDEAPI", 103, b"NDDESHAREGETINFO", Api::NddeShareGetInfo),
    (b"NDDEAPI", 104, b"NDDESHARESETINFO", Api::NddeShareSetInfo),
    (
        b"NDDEAPI",
        109,
        b"NDDEISVALIDSHARENAME",
        Api::NddeIsValidShareName,
    ),
    (
        b"NDDEAPI",
        110,
        b"NDDEISVALIDPASSWORD",
        Api::NddeIsValidPassword,
    ),
    (b"NDDEAPI", 111, b"NDDEISVALIDTOPIC", Api::NddeIsValidTopic),
    (b"NDDEAPI", 114, b"NDDEGETWINDOW", Api::NddeGetWindow),
    (
        b"NDDEAPI",
        115,
        b"NDDEISSHARINGALLOWED",
        Api::NddeIsSharingAllowed,
    ),
    (b"SOUND", 1, b"OPENSOUND", Api::OpenSound),
    (b"SOUND", 2, b"CLOSESOUND", Api::CloseSound),
    (b"SOUND", 4, b"SETVOICENOTE", Api::SetVoiceNote),
    (b"SOUND", 5, b"SETVOICEACCENT", Api::SetVoiceAccent),
    (b"SOUND", 9, b"STARTSOUND", Api::StartSound),
    (b"SOUND", 10, b"STOPSOUND", Api::StopSound),
    (b"COMMCTRL", 2, b"MENUHELP", Api::MenuHelp),
    (
        b"COMMCTRL",
        8,
        b"CREATEMAPPEDBITMAP",
        Api::CreateMappedBitmap,
    ),
    (b"TOOLHELP", 73, b"NOTIFYREGISTER", Api::NotifyRegister),
    (b"TOOLHELP", 74, b"NOTIFYUNREGISTER", Api::NotifyUnregister),
    (b"KEYBOARD", 133, b"GETKEYNAMETEXT", Api::GetKeyNameText),
    (b"COMMDLG", 5, b"CHOOSECOLOR", Api::ChooseColor),
    (b"USER", 65, b"GETSCROLLRANGE", Api::GetScrollRange),
    (b"USER", 185, b"GRAYSTRING", Api::GrayString),
    (b"USER", 100, b"DLGDIRLIST", Api::DlgDirList),
    (b"USER", 105, b"FLASHWINDOW", Api::FlashWindow),
    (b"USER", 99, b"DLGDIRSELECT", Api::DlgDirSelect),
    (b"USER", 126, b"INVALIDATERGN", Api::InvalidateRgn),
    (b"USER", 161, b"GETMENUSTRING", Api::GetMenuString),
    (b"USER", 196, b"TABBEDTEXTOUT", Api::TabbedTextOut),
    (b"USER", 200, b"OPENCOMM", Api::OpenComm),
    (b"USER", 201, b"SETCOMMSTATE", Api::SetCommState),
    (b"USER", 202, b"GETCOMMSTATE", Api::GetCommState),
    (b"USER", 203, b"GETCOMMERROR", Api::GetCommError),
    (b"USER", 205, b"WRITECOMM", Api::WriteComm),
    (b"USER", 207, b"CLOSECOMM", Api::CloseComm),
    (b"USER", 215, b"FLUSHCOMM", Api::FlushComm),
    (b"USER", 222, b"GETKEYBOARDSTATE", Api::GetKeyboardState),
    (b"USER", 223, b"SETKEYBOARDSTATE", Api::SetKeyboardState),
    (b"USER", 277, b"GETDLGCTRLID", Api::GetDlgCtrlID),
    (b"USER", 464, b"DRAGOBJECT", Api::DragObject),
    (b"USER", 30, b"WINDOWFROMPOINT", Api::WindowFromPoint),
    (b"USER", 120, b"GETMESSAGETIME", Api::GetMessageTime),
    (b"USER", 123, b"CALLMSGFILTER", Api::CallMsgFilter),
    (
        b"USER",
        146,
        b"GETCLIPBOARDFORMATNAME",
        Api::GetClipboardFormatName,
    ),
    (b"USER", 147, b"SETCLIPBOARDVIEWER", Api::SetClipboardViewer),
    (
        b"USER",
        149,
        b"CHANGECLIPBOARDCHAIN",
        Api::ChangeClipboardChain,
    ),
    (b"USER", 151, b"CREATEMENU", Api::CreateMenu),
    (b"USER", 162, b"HILITEMENUITEM", Api::HiliteMenuItem),
    (b"USER", 204, b"READCOMM", Api::ReadComm),
    (b"USER", 208, b"SETCOMMEVENTMASK", Api::SetCommEventMask),
    (b"USER", 210, b"SETCOMMBREAK", Api::SetCommBreak),
    (b"USER", 211, b"CLEARCOMMBREAK", Api::ClearCommBreak),
    (b"USER", 214, b"ESCAPECOMMFUNCTION", Api::EscapeCommFunction),
    (b"USER", 218, b"DIALOGBOXINDIRECT", Api::DialogBoxIndirect),
    (
        b"USER",
        219,
        b"CREATEDIALOGINDIRECT",
        Api::CreateDialogIndirect,
    ),
    (b"USER", 228, b"GETNEXTDLGTABITEM", Api::GetNextDlgTabItem),
    (b"USER", 319, b"SCROLLWINDOWEX", Api::ScrollWindowEx),
    (b"USER", 368, b"COPYICON", Api::CopyIcon),
    (
        b"USER",
        372,
        b"GETINTERNALICONHEADER",
        Api::GetInternalIconHeader,
    ),
    (b"USER", 416, b"TRACKPOPUPMENU", Api::TrackPopupMenu),
    (b"USER", 456, b"LOADICONHANDLER", Api::LoadIconHandler),
    (b"USER", 459, b"DUMPICON", Api::DumpIcon),
    (b"USER", 462, b"CALCCHILDSCROLL", Api::CalcChildScroll),
    (b"USER", 499, b"WNETERRORTEXT", Api::WNetErrorText),
    (b"USER", 515, b"WNETBROWSEDIALOG", Api::WNetBrowseDialog),
    (b"USER", 517, b"WNETADDCONNECTION", Api::WNetAddConnection),
    (
        b"USER",
        518,
        b"WNETCANCELCONNECTION",
        Api::WNetCancelConnection,
    ),
    (
        b"USER",
        523,
        b"WNETRESTORECONNECTION",
        Api::WNetRestoreConnection,
    ),
    (b"USER", 525, b"WNETCONNECTDIALOG", Api::WNetConnectDialog),
    (
        b"USER",
        526,
        b"WNETDISCONNECTDIALOG",
        Api::WNetDisconnectDialog,
    ),
    (
        b"USER",
        527,
        b"WNETCONNECTIONDIALOG",
        Api::WNetConnectionDialog,
    ),
    (b"USER", 529, b"WNETPROPERTYDIALOG", Api::WNetPropertyDialog),
    (
        b"USER",
        530,
        b"WNETGETDIRECTORYTYPE",
        Api::WNetGetDirectoryType,
    ),
    (
        b"USER",
        531,
        b"WNETDIRECTORYNOTIFY",
        Api::WNetDirectoryNotify,
    ),
    (
        b"USER",
        532,
        b"WNETGETPROPERTYTEXT",
        Api::WNetGetPropertyText,
    ),
    (b"GDI", 38, b"ESCAPE", Api::Escape),
    (b"GDI", 104, b"RECTVISIBLE", Api::RectVisible),
    (b"GDI", 123, b"PLAYMETAFILE", Api::PlayMetaFile),
    (b"GDI", 47, b"COMBINERGN", Api::CombineRgn),
    (
        b"GDI",
        49,
        b"CREATEBITMAPINDIRECT",
        Api::CreateBitmapIndirect,
    ),
    (b"GDI", 100, b"LINEDDA", Api::LineDDA),
    (b"GDI", 160, b"SETMETAFILEBITS", Api::SetMetaFileBits),
    (b"GDI", 63, b"CREATEPOLYGONRGN", Api::CreatePolygonRgn),
    (b"GDI", 127, b"DELETEMETAFILE", Api::DeleteMetaFile),
    (b"GDI", 151, b"COPYMETAFILE", Api::CopyMetaFile),
    (b"GDI", 175, b"ENUMMETAFILE", Api::EnumMetaFile),
    (b"GDI", 176, b"PLAYMETAFILERECORD", Api::PlayMetaFileRecord),
    (b"GDI", 307, b"GETCHARABCWIDTHS", Api::GetCharABCWidths),
    (b"GDI", 345, b"GETTEXTALIGN", Api::GetTextAlign),
    (b"KERNEL", 54, b"GETINSTANCEDATA", Api::GetInstanceData),
    (b"KERNEL", 166, b"WINEXEC", Api::WinExec),
    (b"KERNEL", 11, b"LOCALHANDLE", Api::LocalHandle),
    (b"KERNEL", 56, b"THROW", Api::Throw),
    (b"KERNEL", 106, b"SETSWAPAREASIZE", Api::SetSwapAreaSize),
    (b"KERNEL", 121, b"LOCALSHRINK", Api::LocalShrink),
    (b"KERNEL", 168, b"DIRECTRESALLOC", Api::DirectResAlloc),
    (b"KERNEL", 175, b"ALLOCSELECTOR", Api::AllocSelector),
    (b"KERNEL", 176, b"FREESELECTOR", Api::FreeSelector),
    (b"KERNEL", 180, b"LONGPTRADD", Api::LongPtrAdd),
    (b"KERNEL", 184, b"GLOBALDOSALLOC", Api::GlobalDOSAlloc),
    (b"KERNEL", 185, b"GLOBALDOSFREE", Api::GlobalDOSFree),
];

struct Segment {
    bytes: Vec<u8>,
    data: bool,
}
// Internal fixups with segment FF name a one-based entry table ordinal.
// Decode bundles once so repeated calls cannot force quadratic scans.
fn entries(h: &[u8], count: usize) -> Result<Vec<Option<(u16, u16)>>> {
    let start = word(h, 4)? as usize;
    let size = word(h, 6)? as usize;
    let mut table = h.get(start..start + size).ok_or(Error::Truncated)?;
    let mut result = vec![None];
    while let Some((&n, rest)) = table.split_first() {
        if n == 0 {
            break;
        }
        let (&kind, rest) = rest.split_first().ok_or(Error::Truncated)?;
        table = rest;
        if result.len() + n as usize > 65536 {
            return Err(Error::Limit);
        }
        for _ in 0..n {
            let entry = match kind {
                0 => None,
                0xff => {
                    let r = table.get(..6).ok_or(Error::Truncated)?;
                    table = &table[6..];
                    Some((selector(index(r[3] as u16, count)?), word(r, 4)?))
                }
                n => {
                    let off = word(table, 1)?;
                    table = &table[3..];
                    if n == 0xfe {
                        None
                    } else {
                        Some((selector(index(n as u16, count)?), off))
                    }
                }
            };
            result.push(entry);
        }
    }
    Ok(result)
}

// Copy supported resources within one budget. Named resources use private high IDs.
fn strings(
    h: &[u8],
    file: &[u8],
    named: &mut Vec<(u16, Vec<u8>, u16)>,
) -> Result<Vec<(u16, u16, Vec<u8>)>> {
    let mut pos = word(h, 36)? as usize;
    let base = pos;
    let end = word(h, 38)? as usize;
    let mut out = Vec::new();
    if pos == 0 || pos == end {
        return Ok(out);
    }
    let table = h.get(..end).ok_or(Error::Truncated)?;
    let shift = word(table, pos)?;
    if shift > 16 {
        return Err(Error::Format);
    }
    pos += 2;
    let mut budget = 2 * 1024 * 1024usize;
    loop {
        let kind = word(table, pos)?;
        if kind == 0 {
            break;
        }
        let n = word(table, pos + 2)? as usize;
        pos += 8;
        if kind < 0x8000 && !named.iter().any(|&(k, _, key)| k == 0 && key == kind) {
            if named.len() >= 512 {
                return Err(Error::Limit);
            }
            named.push((0, name(table, base + kind as usize)?.to_vec(), kind));
        }
        for _ in 0..n {
            let item = table.get(pos..pos + 12).ok_or(Error::Truncated)?;
            pos += 12;
            let id = word(item, 6)?;
            if kind < 0x8000
                || matches!(
                    kind,
                    0x8002
                        | 0x8003
                        | 0x8004
                        | 0x8005
                        | 0x8006
                        | 0x8009
                        | 0x800a
                        | 0x800c
                        | 0x800e
                        | 0x8010
                )
            {
                let rid = if id & 0x8000 != 0 {
                    id & 0x7fff
                } else {
                    if named.len() >= 512 {
                        return Err(Error::Limit);
                    }
                    let key = 0x8000 + named.len() as u16;
                    named.push((kind, name(table, base + id as usize)?.to_vec(), key));
                    key
                };
                let start = (word(item, 0)? as usize) << shift;
                let size = (word(item, 2)? as usize) << shift;
                budget = budget.checked_sub(size).ok_or(Error::Limit)?;
                out.push((
                    kind,
                    rid,
                    file.get(start..start + size)
                        .ok_or(Error::Truncated)?
                        .to_vec(),
                ));
            }
        }
    }
    Ok(out)
}

/// Visit import relocation records independently of execution support.
pub fn imports(file: &[u8], mut visit: impl FnMut(&[u8], u16, Option<&[u8]>, bool)) -> Result<()> {
    let (h, count, shift, tab, modules, names) = header(file)?;
    let mut budget = 65536usize;
    for i in 0..count {
        let t = tab + 8 * i;
        if word(h, t + 4)? & 0x100 == 0 {
            continue;
        }
        let start = (word(h, t)? as usize) << shift;
        let len = match word(h, t + 2)? {
            0 => 65536,
            n => n as usize,
        };
        let table = start + len;
        let records = word(file, table)? as usize;
        budget = budget.checked_sub(records).ok_or(Error::Limit)?;
        for j in 0..records {
            let at = table + 2 + j * 8;
            let r = file.get(at..at + 8).ok_or(Error::Truncated)?;
            let kind = r[1] & 3;
            if kind != 1 && kind != 2 {
                continue;
            }
            let module = &modules[index(word(r, 4)?, modules.len())?];
            let v = word(r, 6)?;
            let sym = if kind == 2 {
                Some(name(h, names + v as usize)?)
            } else {
                None
            };
            let id = resolve(module, v, sym);
            visit(
                module,
                v,
                sym.or_else(|| id.map(|n| API[n].2)),
                id.is_some()
                    || (sym.is_none()
                        && matches!(v, 113 | 114 | 173 | 178 | 193 | 194)
                        && module.eq_ignore_ascii_case(b"KERNEL")),
            );
        }
    }
    Ok(())
}
fn resolve(module: &[u8], v: u16, sym: Option<&[u8]>) -> Option<usize> {
    API.iter().position(|(m, n, s, _)| {
        m.eq_ignore_ascii_case(module) && sym.map_or(v == *n, |x| s.eq_ignore_ascii_case(x))
    })
}

struct Missing {
    module: usize,
    ordinal: u16,
    name: Vec<u8>,
}
pub struct Image {
    missing: Vec<Missing>,
    libraries: Vec<dll::Library>,
    local: core::ops::Range<usize>,
    instance: u16,
    segments: Vec<Segment>,
    cs: u16,
    ip: u16,
    ds: u16,
    ss: u16,
    sp: u16,
    stack_size: u16,
    modules: Vec<Vec<u8>>,
    patches: usize,
    named: Vec<(u16, Vec<u8>, u16)>,
    strings: Vec<(u16, u16, Vec<u8>)>,
}
impl Image {
    pub fn modules(&self) -> impl Iterator<Item = &[u8]> {
        self.modules.iter().map(Vec::as_slice)
    }
    pub fn segment_count(&self) -> usize {
        self.segments.len()
    }
    pub fn patches(&self) -> usize {
        self.patches
    }
    pub fn entry(&self) -> (u16, u16) {
        (self.cs, self.ip)
    }
    pub fn load(file: &[u8]) -> Result<Self> {
        Self::load_with(file, |_| None)
    }
    pub fn load_with(file: &[u8], read: impl FnMut(&str) -> Option<Vec<u8>>) -> Result<Self> {
        Self::link(file, read, false)
    }
    /// Debug only. Unresolved function calls trap before any guest argument is consumed.
    pub fn probe(file: &[u8]) -> Result<Self> {
        Self::probe_with(file, |_| None)
    }
    pub fn probe_with(file: &[u8], read: impl FnMut(&str) -> Option<Vec<u8>>) -> Result<Self> {
        Self::link(file, read, true)
    }
    fn link(
        file: &[u8],
        mut read: impl FnMut(&str) -> Option<Vec<u8>>,
        probe: bool,
    ) -> Result<Self> {
        let mut missing = Vec::new();
        let mut libraries = Vec::new();
        let (h, count, shift, tab, mut modules, _) = header(file)?;
        let ds = index(word(h, 14)?, count)?;
        let cs = index(word(h, 22)?, count)?;
        let ss = match word(h, 26)? {
            0 => ds,
            n => index(n, count)?,
        };
        let mut segments = Vec::new();
        let mut tables = Vec::new();
        let mut local = 0..0;
        let mut initial_sp = word(h, 24)?;
        let mut total = 0;
        for i in 0..count {
            let t = tab + i * 8;
            let start = (word(h, t)? as usize) << shift;
            let flags = word(h, t + 4)?;
            if flags & 6 != 0 {
                return Err(Error::UnsupportedSegment);
            }
            let size = |n: u16| if n == 0 { 65536 } else { n as usize };
            let len = if start == 0 { 0 } else { size(word(h, t + 2)?) };
            let mut alloc = size(word(h, t + 6)?).max(len);
            // Place the initial stack below the local heap so DGROUP can grow
            // without moving live stack frames or near pointers.
            if i == ss && initial_sp == 0 {
                alloc += word(h, 18)? as usize;
                initial_sp = alloc as u16;
            }
            if i == ds {
                let start = alloc;
                alloc += word(h, 16)? as usize;
                local = start..alloc;
            }
            total += alloc;
            if alloc > 65536 || total > 4 * 1024 * 1024 {
                return Err(Error::Limit);
            }
            let mut bytes = vec![0; alloc];
            let raw = file.get(start..start + len).ok_or(Error::Truncated)?;
            if flags & 8 == 0 {
                bytes[..len].copy_from_slice(raw)
            } else {
                let mut pos = 0;
                let mut out = 0;
                while pos < len {
                    let count = word(raw, pos)? as usize;
                    let size = word(raw, pos + 2)? as usize;
                    pos += 4;
                    if count == 0 || size == 0 || out + count * size > alloc {
                        return Err(Error::Format);
                    }
                    let block = raw.get(pos..pos + size).ok_or(Error::Truncated)?;
                    for chunk in bytes[out..out + count * size].chunks_exact_mut(size) {
                        chunk.copy_from_slice(block)
                    }
                    out += count * size;
                    pos += size;
                }
            }
            segments.push(Segment {
                bytes,
                data: flags & 1 != 0,
            });
            if flags & 0x100 != 0 {
                if len == 0 {
                    return Err(Error::Fixup);
                }
                tables.push((i, start + len, if flags & 8 != 0 { alloc } else { len }));
            }
        }
        let ip = word(h, 20)?;
        let sp = initial_sp;
        if segments[cs].data
            || !segments[ss].data
            || !segments[ds].data
            || ip as usize >= segments[cs].bytes.len()
            || sp as usize > segments[ss].bytes.len()
        {
            return Err(Error::Address);
        }
        if word(h, 12)? & 0x8000 != 0 {
            return Err(Error::Format);
        }
        // Publish every selector and export before applying any imports. This
        // also permits cycles in the dependency graph without recursive loading.
        let mut pending = Vec::new();
        let mut cursor = 0;
        while cursor < modules.len() {
            let module = &modules[cursor];
            cursor += 1;
            if module.is_empty()
                || module.len() > 8
                || !module
                    .iter()
                    .all(|c| c.is_ascii_alphanumeric() || *c == b'_')
                || API.iter().any(|a| a.0.eq_ignore_ascii_case(module))
                || modules[..cursor - 1]
                    .iter()
                    .any(|m| m.eq_ignore_ascii_case(module))
            {
                continue;
            }
            let leaf = core::str::from_utf8(module).map_err(|_| Error::Format)?;
            if let Some(bytes) = read(leaf) {
                if libraries.len() >= 16 {
                    return Err(Error::Limit);
                }
                let base = segments.len();
                let (lib, fixups, deps) = dll::map(&bytes, module, &mut segments, &mut total)?;
                libraries.push(lib);
                pending.push((bytes, base, modules.len(), fixups));
                modules.extend(deps);
            }
        }
        let mut patches = 0;
        for (i, (_, _, offset, _)) in pending.iter().enumerate() {
            let end = pending.get(i + 1).map_or(modules.len(), |v| v.2);
            libraries[i].dependencies = modules[*offset..end]
                .iter()
                .filter_map(|m| {
                    libraries
                        .iter()
                        .position(|l| l.name.eq_ignore_ascii_case(m))
                })
                .collect();
        }
        // DLLs may import callbacks from the executable by its resident module name.
        let resident = word(h, 38)? as usize;
        let mut linker = Relocator {
            executable: if resident == 0 {
                &[]
            } else {
                name(h, resident)?
            },
            callbacks: Vec::new(),
            segments: &mut segments,
            libraries: &libraries,
            missing: &mut missing,
            probe,
            patches: &mut patches,
        };
        linker.apply(file, 0, 0, tables)?;
        for (file, base, offset, tables) in pending {
            linker.apply(&file, base, offset, tables)?;
        }
        let mut named = Vec::new();
        Ok(Self {
            missing,
            segments,
            libraries,
            modules,
            cs: selector(cs),
            ds: selector(ds),
            ss: selector(ss),
            ip,
            sp,
            stack_size: word(h, 18)?,
            patches,
            local,
            instance: selector(ds),
            strings: strings(h, file, &mut named)?,
            named,
        })
    }
}

type Header<'a> = (&'a [u8], usize, u16, usize, Vec<Vec<u8>>, usize);
fn header(file: &[u8]) -> Result<Header<'_>> {
    if !file.starts_with(b"MZ") {
        return Err(Error::Format);
    }
    let base = word(file, 60)? as usize | ((word(file, 62)? as usize) << 16);
    let h = file.get(base..).ok_or(Error::Truncated)?;
    if !h.starts_with(b"NE") || h.get(54) != Some(&2) {
        return Err(Error::Format);
    }
    let count = word(h, 28)? as usize;
    let imports = word(h, 30)? as usize;
    let shift = match word(h, 50)? {
        0 => 9,
        n => n,
    };
    if count == 0 || count > 255 || imports > 128 || shift > 16 {
        return Err(Error::Limit);
    }
    let tab = word(h, 34)? as usize;
    let refs = word(h, 40)? as usize;
    let names = word(h, 42)? as usize;
    let mut modules = Vec::new();
    for i in 0..imports {
        modules.push(name(h, names + word(h, refs + 2 * i)? as usize)?.to_vec());
    }
    Ok((h, count, shift, tab, modules, names))
}

type Fixups = Vec<(usize, usize, usize)>;
struct Relocator<'a> {
    executable: &'a [u8],
    callbacks: Vec<Option<(u16, u16)>>,
    segments: &'a mut [Segment],
    libraries: &'a [dll::Library],
    missing: &'a mut Vec<Missing>,
    probe: bool,
    patches: &'a mut usize,
}
impl Relocator<'_> {
    fn apply(
        &mut self,
        file: &[u8],
        base: usize,
        module_base: usize,
        tables: Fixups,
    ) -> Result<()> {
        let (h, count, _, _, modules, names) = header(file)?;
        let imports = modules.len();
        let (segments, libraries, missing, probe, patches) = (
            &mut *self.segments,
            self.libraries,
            &mut *self.missing,
            self.probe,
            &mut *self.patches,
        );
        let mut exports = entries(h, count)?;
        for (sel, _) in exports.iter_mut().flatten() {
            *sel += base as u16 * 8;
        }
        if base == 0 && !libraries.is_empty() {
            self.callbacks = exports.clone();
        }
        for (i, t, len) in tables {
            let b = &mut segments[base + i].bytes[..len];
            let mut occupied = vec![false; len];
            for j in 0..word(file, t)? as usize {
                let r = file
                    .get(t + 2 + j * 8..t + 10 + j * 8)
                    .ok_or(Error::Truncated)?;
                let a = word(r, 4)?;
                let v = word(r, 6)?;
                // NE OSFIXUP records for native coprocessor instructions already contain
                // WAIT + ESC or a segment override. Leave those bytes intact for the CPU.
                if r[0] == 5 && r[1] == 7 && v == 0 {
                    let at = word(r, 2)? as usize;
                    let pair = b.get(at..at + 2).ok_or(Error::Fixup)?;
                    if matches!(
                        (a, pair[0], pair[1]),
                        (1, 0x9b, 0x3e)
                            | (2, 0x9b, 0x36)
                            | (3, 0x9b, 0x2e)
                            | (4, 0x9b, 0x26)
                            | (5, 0x9b, 0xd8..=0xdf)
                            | (6, 0x90, 0x9b)
                    ) {
                        if occupied[at] || occupied[at + 1] {
                            return Err(Error::Fixup);
                        }
                        occupied[at..at + 2].fill(true);
                        continue;
                    }
                }
                let (sel, off) = match r[1] & !4 {
                    1 if matches!(v, 113 | 114 | 173 | 193 | 194)
                        && matches!(r[0], 0 | 5)
                        && modules[index(a, imports)?].eq_ignore_ascii_case(b"KERNEL") =>
                    {
                        (
                            0,
                            match v {
                                113 => 3,
                                114 => 8,
                                193 => 0xf007,
                                194 => 0xf00f,
                                _ => 0,
                            },
                        )
                    }
                    1 if v == 178
                        && modules[index(a, imports)?].eq_ignore_ascii_case(b"KERNEL") =>
                    {
                        (0x413, 0x413)
                    }
                    0 if a & 255 == 255 => exports
                        .get(v as usize)
                        .copied()
                        .flatten()
                        .ok_or(Error::Fixup)?,
                    0 => (selector(base + index(a & 255, count)?), v),
                    kind @ (1 | 2) => {
                        let m = index(a, imports)?;
                        let by_name = if kind == 2 {
                            Some(name(h, names + v as usize)?)
                        } else {
                            None
                        };
                        resolve(&modules[m], v, by_name)
                            .map(|id| (GATE, id as u16))
                            .or_else(|| {
                                if base != 0
                                    && by_name.is_none()
                                    && !self.executable.is_empty()
                                    && self.executable.eq_ignore_ascii_case(&modules[m])
                                {
                                    return *self.callbacks.get(v as usize)?;
                                }
                                libraries
                                    .iter()
                                    .find(|l| l.name.eq_ignore_ascii_case(&modules[m]))?
                                    .find(v, by_name)
                            })
                            .or_else(|| {
                                if !probe || !matches!(r[0], 2 | 3 | 5) || missing.len() >= 4096 {
                                    return None;
                                }
                                missing.push(Missing {
                                    module: module_base + m,
                                    ordinal: v,
                                    name: by_name.unwrap_or_default().to_vec(),
                                });
                                Some((GATE, (API.len() + missing.len() - 1) as u16))
                            })
                            .ok_or(Error::Import {
                                module: m + 1,
                                ordinal: (kind == 1).then_some(v),
                            })?
                    }
                    _ => return Err(Error::Fixup),
                };
                let mut p = word(r, 2)?;
                if p == 0xffff {
                    return Err(Error::Fixup);
                }
                while p != 0xffff {
                    *patches += 1;
                    if *patches > 262144 {
                        return Err(Error::Limit);
                    }
                    let at = p as usize;
                    if r[0] == 0 && r[1] & 4 != 0 {
                        let used = occupied.get_mut(at).ok_or(Error::Fixup)?;
                        if *used {
                            return Err(Error::Fixup);
                        }
                        *used = true;
                        b[at] = b[at].wrapping_add(off as u8);
                        break;
                    }
                    let width = if r[0] == 3 { 4 } else { 2 };
                    let span = occupied.get_mut(at..at + width).ok_or(Error::Fixup)?;
                    if span.contains(&true) {
                        return Err(Error::Fixup);
                    }
                    span.fill(true);
                    let add = r[1] & 4 != 0;
                    let prev = word(b, at)?;
                    p = if add { 65535 } else { prev };
                    let value = match r[0] {
                        2 => sel,
                        3 | 5 => off,
                        _ => return Err(Error::Fixup),
                    };
                    let value = if add { value.wrapping_add(prev) } else { value };
                    b[at..at + 2].copy_from_slice(&value.to_le_bytes());
                    if r[0] == 3 {
                        b.get_mut(at + 2..at + 4)
                            .ok_or(Error::Fixup)?
                            .copy_from_slice(&sel.to_le_bytes());
                    }
                }
            }
        }

        Ok(())
    }
}
