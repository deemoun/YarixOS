/* Small-model declarations used by the W16Run build of Janus Notepad. */
#include "upstream/notepad_res.h"
typedef unsigned Word;
typedef Word HINSTANCE, HACCEL, HWND, HANDLE, BOOL, WPARAM, LPARAM, UINT, DWORD, ATOM, LRESULT, HBRUSH, LPSTR, LPCSTR;
typedef void VOID;
typedef struct { Word hwnd,message,wParam,lo,hi,time1,time2,x,y; } MSG;
typedef struct { Word left,top,right,bottom; } RECT;
typedef struct { Word style,lpfnWndProc,cs,cbClsExtra,cbWndExtra,hInstance,hIcon,hCursor,hbrBackground,lpszMenuName,menuSeg,lpszClassName,ds; } WNDCLASS;
#define PASCAL
#define WINAPI
#define NULL 0
#define FALSE 0
#define TRUE 1
#define CW_USEDEFAULT 0x8000
#define MAKEINTRESOURCE(x) x
#define WS_OVERLAPPEDWINDOW 0xcf
#define WS_CLIPCHILDREN 0x200
#define WS_CHILD 0x4000
#define WS_VISIBLE 0x1000
#define WS_BORDER 0x80
#define WS_VSCROLL 0x20
#define WS_HSCROLL 0x10
#define ES_MULTILINE 4
#define ES_NOHIDESEL 0x100
#define ES_AUTOHSCROLL 0x80
#define ES_AUTOVSCROLL 0x40
#define WM_SETFONT 48
#define WM_CREATE 1
#define WM_DESTROY 2
#define WM_CLOSE 16
#define WM_COMMAND 273
#define EM_EMPTYUNDOBUFFER 0x41d
#define EM_GETMODIFY 0x408
#define EM_SETMODIFY 0x409
#define IDC_ARROW 32512
#define CS_HREDRAW 2
#define CS_VREDRAW 1
#define COLOR_WINDOW 5
#define LOWORD(x) (x)
#define MAX_STRING_LEN 255
#define SIZEOF(a) sizeof(a)
#define IDYES 6
#define IDNO 7
#define IDCANCEL 2
#define memset(a,b,c) ((void)0) /* zero-filled NE globals, one entry per process */
#define HandleCommandLine(s) ((void)0)
#define NOTEPAD_InitData() ((void)0)
#define CreateWindow(a,b,c,d,e,f,g,h,i,j,k) CreateFrame(a,b,c,((c)&WS_CHILD)?196:0,d,e,f,g,h,i,j,k)
typedef struct {
 Word hInstance,hMainWnd,hFindReplaceDlg,hEdit,hFont,bWrapLongLines;
 Word iTime,iTLZero;
 char s1159[10],s2359[10],sTime[6],sDate[4],sShortDate[20];
 char szFileName[64],szFileTitle[64],lfFont[64];
} NOTEPAD_GLOBALS;
NOTEPAD_GLOBALS Globals;
static ATOM aFINDMSGSTRING;
extern Word RegisterWindowMessage(),GetProfileString(),GetProfileInt(),LoadIcon(),LoadCursor(),RegisterClass(),CreateFrame(),GetClientRect(),CreateFontIndirect(),SendMessage(),LoadString(),lstrcpy(),lstrcat(),SetWindowText(),SetFocus(),ShowWindow(),UpdateWindow(),LoadAccelerators(),GetMessage(),TranslateAccelerator(),IsDialogMessage(),TranslateMessage(),DispatchMessage(),DestroyWindow(),PostQuitMessage(),DefWindowProc(),MessageBox(),GetWindowText(),GetWindowTextLength(),_lcreat(),_lwrite(),_lopen(),_lread(),_lclose(),_llseek(),GetOpenFileName(),GetSaveFileName();
static Word NOTEPAD_WndProc(Word,Word,Word,Word);
static void DIALOG_FileSave(void);
static void SetFileName(const char *name){
 lstrcpy(Globals.szFileName,name);
 lstrcpy(Globals.szFileTitle,name);
}
static Word AlertFileNotSaved(char *unused){
 return MessageBox(Globals.hMainWnd,"Save changes to a new file?","Notepad",3);
}
static Word saved;
