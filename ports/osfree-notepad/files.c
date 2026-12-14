/* The upstream file pickers are disabled. Bind them to host-granted files. */
static char buffer[30001];
static Word ofn[40];
static char path[128];
extern Word DataSelector(void);
static void prepare(void){
 ofn[0]=80;
 ofn[12]=(Word)path;
 ofn[13]=DataSelector();
 ofn[14]=128;
}
static void DIALOG_FileSave(void){
 saved=0;
 Word n=GetWindowTextLength(Globals.hEdit);
 if(n>30000){ MessageBox(0,"Document too large","Notepad",0);return; }
 prepare();
 if(!GetSaveFileName(ofn))return;
 Word file=_lcreat(path,0);
 if(file==65535){MessageBox(0,"Cannot create the selected file.","Notepad",0);return;}
 GetWindowText(Globals.hEdit,buffer,30001);
 Word written=0;
 if(n)written=_lwrite(file,buffer,n);
 Word closed=_lclose(file);
 if(closed!=0){MessageBox(0,"Could not finish saving","Notepad",0);return;}
 if(written!=n){MessageBox(0,"Write failed","Notepad",0);return;}
 SendMessage(Globals.hEdit,EM_SETMODIFY,0,0);
 SetFileName(path);
 UpdateWindowCaption();
 saved=1;
}
static void DIALOG_FileOpen(void){
 if(!DoCloseFile())return;
 prepare();
 if(!GetOpenFileName(ofn))return;
 Word file=_lopen(path,0);
 if(file==65535){MessageBox(0,"Cannot open file","Notepad",0);return;}
 Word n=_lread(file,buffer,30001);
 _lclose(file);
 if(n>30000){MessageBox(0,"Cannot read file or too large","Notepad",0);return;}
 buffer[n]=0;
 SetWindowText(Globals.hEdit,buffer);
 SetFileName(path);
 UpdateWindowCaption();
 SendMessage(Globals.hEdit,EM_SETMODIFY,0,0);
 SetFocus(Globals.hEdit);
}
