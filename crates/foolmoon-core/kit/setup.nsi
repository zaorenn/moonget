; The installer of every FoolMoon app but the launcher (which has Tauri's). Per user, no
; administrator needed, into %LOCALAPPDATA%\FoolMoon\<app>. kit/pack.mjs calls it with:
;
;   ID       the app's id in apps.json and in its named events   moonfiles
;   NAME     the name people see                                 MoonFiles
;   VERSION  1.3.0
;   AUMID    the id Windows knows the app by                      FoolMoon.MoonFiles
;   EXE      the program a shortcut opens                        moonfiles.exe
;   DIR      its folder under %LOCALAPPDATA%\FoolMoon            MoonFiles
;   PAYLOAD  the folder whose content is installed
;   OUT      the installer to write
;   KIT      this folder
;   REPO     the page its source is at
;   LEGAL    (optional) the licence text to show, for a licence that asks for it
;
; /S no window · /R open the app when done · /NOSHORTCUT no Start menu entry
;
; A running app is asked to close (the Local\FoolMoon.<id>.quit event, crates/foolmoon-core call.rs)
; and waited for. It is never ended: with unsaved work in it the installer stops instead.
; The app is called with --leave before it is removed, to take back what it set in Windows.

Unicode true
ManifestDPIAware true
ManifestSupportedOS all
RequestExecutionLevel user
SetCompressor /SOLID lzma
!include MUI2.nsh
!include FileFunc.nsh
!include TextFunc.nsh
!include LogicLib.nsh
!include x64.nsh
!include WinVer.nsh
!include "Win\COM.nsh"
!include "Win\Propkey.nsh"

Name "${NAME}"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\FoolMoon\${DIR}"
BrandingText " "
ShowInstDetails nevershow
ShowUninstDetails nevershow
SpaceTexts none
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\FoolMoon.${ID}"
VIProductVersion "${VERSION4}"
VIAddVersionKey ProductName "${NAME}"
VIAddVersionKey ProductVersion "${VERSION}"
VIAddVersionKey FileVersion "${VERSION}"
VIAddVersionKey FileDescription "${NAME} setup"
VIAddVersionKey CompanyName "FoolMoon"
VIAddVersionKey LegalCopyright "${LICENSE}"

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!include "${KIT}\dark.nsh"
!define MUI_BGCOLOR ${DARK_GROUND}
!define MUI_TEXTCOLOR ${DARK_INK}
!define MUI_CUSTOMFUNCTION_GUIINIT DarkFrame
!define MUI_CUSTOMFUNCTION_UNGUIINIT un.DarkFrame
!define MUI_HEADERIMAGE
!define MUI_HEADERIMAGE_RIGHT
!define MUI_HEADERIMAGE_BITMAP "${KIT}\head.bmp"
!define MUI_HEADERIMAGE_UNBITMAP "${KIT}\head.bmp"
!define MUI_WELCOMEFINISHPAGE_BITMAP "${KIT}\side.bmp"
!define MUI_UNWELCOMEFINISHPAGE_BITMAP "${KIT}\side.bmp"
!define MUI_WELCOMEPAGE_TITLE "$(hello)"
!define MUI_WELCOMEPAGE_TEXT "$(about)"
!define MUI_FINISHPAGE_TITLE "$(ready)"
!define MUI_FINISHPAGE_TEXT "$(readyText)"
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "$(openIt)"
!define MUI_FINISHPAGE_NOREBOOTSUPPORT
!define MUI_INSTFILESPAGE_COLORS "F5EEEE 151110"
!define MUI_INSTFILESPAGE_PROGRESSBAR "smooth"
!define MUI_PAGE_HEADER_TEXT "${NAME}"
!define MUI_PAGE_HEADER_SUBTEXT " "

!insertmacro MUI_PAGE_WELCOME
!ifdef LEGAL
  !define MUI_PAGE_CUSTOMFUNCTION_SHOW DarkPage
  !insertmacro MUI_PAGE_LICENSE "${LEGAL}"
!endif
!define MUI_PAGE_CUSTOMFUNCTION_SHOW DarkPage
!insertmacro MUI_PAGE_INSTFILES
!define MUI_PAGE_CUSTOMFUNCTION_SHOW FinishShow
!insertmacro MUI_PAGE_FINISH
!define MUI_PAGE_CUSTOMFUNCTION_SHOW un.DarkPage
!insertmacro MUI_UNPAGE_CONFIRM
!define MUI_PAGE_CUSTOMFUNCTION_SHOW un.DarkPage
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Turkish"

!insertmacro DARK_WINDOW ""
!insertmacro DARK_WINDOW "un."

Function FinishShow
  !insertmacro DARK_CHECK $mui.FinishPage.Run
FunctionEnd

LangString hello ${LANG_ENGLISH} "${NAME}"
LangString hello ${LANG_TURKISH} "${NAME}"
LangString about ${LANG_ENGLISH} "Version ${VERSION}$\r$\n$\r$\nIt is installed for you alone, so Windows asks for no administrator. Your settings and files stay where they are, now and if you remove it.$\r$\n$\r$\nFoolMoon updates it from its Apps page."
LangString about ${LANG_TURKISH} "Sürüm ${VERSION}$\r$\n$\r$\nYalnızca senin için kurulur; Windows yönetici izni istemez. Ayarların ve dosyaların şimdi de, kaldırırsan da yerinde kalır.$\r$\n$\r$\nFoolMoon onu Uygulamalar sayfasından günceller."
LangString ready ${LANG_ENGLISH} "${NAME} is ready"
LangString ready ${LANG_TURKISH} "${NAME} hazır"
LangString readyText ${LANG_ENGLISH} "It is in the Start menu."
LangString readyText ${LANG_TURKISH} "Başlat menüsünde bulabilirsin."
LangString openIt ${LANG_ENGLISH} "Open it now"
LangString openIt ${LANG_TURKISH} "Şimdi aç"
LangString busy ${LANG_ENGLISH} "${NAME} is still open. Save your work and close it, then try again."
LangString busy ${LANG_TURKISH} "${NAME} hâlâ açık. İşini kaydedip kapat, sonra yeniden dene."
LangString old ${LANG_ENGLISH} "${NAME} needs 64-bit Windows 10 or later."
LangString old ${LANG_TURKISH} "${NAME} için 64 bit Windows 10 ya da sonrası gerekiyor."

; Leaves 1 in $R9 when the app's program cannot be written, which is so while it runs
!macro LOCKED un
Function ${un}Locked
  StrCpy $R9 0
  ${If} ${FileExists} "$INSTDIR\${EXE}"
    ClearErrors
    FileOpen $R8 "$INSTDIR\${EXE}" a
    ${If} ${Errors}
      StrCpy $R9 1
    ${Else}
      FileClose $R8
    ${EndIf}
  ${EndIf}
FunctionEnd

; Says "quit" to the app. Each word wakes one listener, and an app may run as several programs (MoonFiles: the Dock, Peek and
; the main one), so it is said again each time it is asked.
Function ${un}SayQuit
  System::Call 'kernel32::OpenEventW(i 2, i 0, w "Local\FoolMoon.${ID}.quit") p .r0'
  ${If} $0 P<> 0
    System::Call 'kernel32::SetEvent(p r0)'
    System::Call 'kernel32::CloseHandle(p r0)'
  ${EndIf}
FunctionEnd

Function ${un}AskToClose
  ; ten seconds, looked at four times a second, asked again each time
  ${For} $R7 1 40
    Call ${un}SayQuit
    Call ${un}Locked
    ${If} $R9 = 0
      ${Break}
    ${EndIf}
    Sleep 250
  ${Next}
FunctionEnd

Function ${un}SetAside
  FindFirst $R6 $R5 "$INSTDIR\*.exe"
  ${DoWhile} $R5 != ""
    ${If} $R5 != "uninstall.exe"
      ClearErrors
      Delete "$INSTDIR\$R5"
      ${If} ${Errors}
        ; the copy that stepped aside last time may still run too (a terminal left open through two updates): the next free name
        StrCpy $R4 ""
        StrCpy $R3 1
        ${Do}
          ClearErrors
          Delete "$INSTDIR\$R4$R5.old"
          Rename "$INSTDIR\$R5" "$INSTDIR\$R4$R5.old"
          ${IfNot} ${Errors}
          ${OrIf} $R3 >= 9
            ${ExitDo}
          ${EndIf}
          IntOp $R3 $R3 + 1
          StrCpy $R4 "$R3-"
        ${Loop}
      ${EndIf}
    ${EndIf}
    FindNext $R6 $R5
  ${Loop}
  FindClose $R6
FunctionEnd

Function ${un}Closed
  again:
  Call ${un}Locked
  ${If} $R9 = 0
    Return
  ${EndIf}
  Call ${un}AskToClose
  ${If} $R9 = 0
    Return
  ${EndIf}
  ; Still running: it would not close, or something keeps it running (MoonFiles' shell guard starts the dock again at once).
  ; A running program can still be renamed, so the ones in use step aside and the new files take their names; the copies
  ; that stepped aside go at the next install (SetAside). Updating never needs the app closed by hand.
  Call ${un}SetAside
  Call ${un}Locked
  ${If} $R9 = 0
    Return
  ${EndIf}
  IfSilent give_up
  MessageBox MB_RETRYCANCEL|MB_ICONINFORMATION "$(busy)" IDRETRY again
  give_up:
  SetErrorLevel 5
  Quit
FunctionEnd
!macroend
; Takes a file away. One that a running program holds (a library another program has loaded, the guard
; of a session) cannot be deleted but can be renamed: it goes by another name until it is let go.
!macro AWAY FILE
  !define A ${__COUNTER__}
  Delete "${FILE}.old"
  Delete "${FILE}.2.old"
  ClearErrors
  Delete "${FILE}"
  IfErrors 0 gone_${A}
    ClearErrors
    Rename "${FILE}" "${FILE}.old"
    ; (that name is held as well, by the version before)
    IfErrors 0 +2
      Rename "${FILE}" "${FILE}.2.old"
    Delete /REBOOTOK "${FILE}.old"
    Delete /REBOOTOK "${FILE}.2.old"
  gone_${A}:
  ClearErrors
  !undef A
!macroend

; Does WHAT to every line of a list. (Asking ${Errors} also clears it, so the end of the file is asked
; for in one place only.)
!macro EACH LIST WHAT
  !define L ${__LINE__}
  ClearErrors
  FileOpen $1 "$INSTDIR\${LIST}.txt" r
  IfErrors none_${L}
  next_${L}:
    ClearErrors
    FileReadUTF16LE $1 $2
    IfErrors end_${L}
    ${TrimNewLines} $2 $2
    StrCmp $2 "" next_${L}
    !if "${WHAT}" == "AWAY"
      !insertmacro AWAY "$INSTDIR\$2"
    !else
      ${WHAT} "$INSTDIR\$2"
    !endif
    Goto next_${L}
  end_${L}:
  FileClose $1
  none_${L}:
  ClearErrors
  !undef L
!macroend
; The app's id on its shortcut: Windows shows an app's notifications, and keeps its pin and its windows
; together, by it.
!macro NAMED LINK
  !insertmacro ComHlpr_CreateInProcInstance ${CLSID_ShellLink} ${IID_IShellLink} r0 ""
  ${If} $0 P<> 0
    ${IUnknown::QueryInterface} $0 '("${IID_IPersistFile}",.r1)'
    ${If} $1 P<> 0
      ${IPersistFile::Load} $1 '("${LINK}", ${STGM_READWRITE})'
      ${IUnknown::QueryInterface} $0 '("${IID_IPropertyStore}",.r2)'
      ${If} $2 P<> 0
        System::Call 'Oleaut32::SysAllocString(w "${AUMID}") i.r3'
        System::Call '*${SYSSTRUCT_PROPERTYKEY}(${PKEY_AppUserModel_ID})p.r4'
        System::Call '*${SYSSTRUCT_PROPVARIANT}(${VT_BSTR},,&i4 $3)p.r5'
        ${IPropertyStore::SetValue} $2 '($4,$5)'
        System::Call 'Oleaut32::SysFreeString(i $3)'
        System::Free $4
        System::Free $5
        ${IPropertyStore::Commit} $2 ""
        ${IUnknown::Release} $2 ""
        ${IPersistFile::Save} $1 '("${LINK}",1)'
      ${EndIf}
      ${IUnknown::Release} $1 ""
    ${EndIf}
    ${IUnknown::Release} $0 ""
  ${EndIf}
!macroend

!insertmacro LOCKED ""

!ifdef RESTART
; Leaves 1 in $R9 when the program $R4 runs (it cannot be written then)
Function Running
  StrCpy $R9 0
  ${If} ${FileExists} "$R4"
    ClearErrors
    FileOpen $R8 "$R4" a
    ${If} ${Errors}
      StrCpy $R9 1
    ${Else}
      FileClose $R8
    ${EndIf}
  ${EndIf}
FunctionEnd
!endif

; What ran before the update starts again after it (foolmoon.json: restart), so an update does not leave the user without the
; app's background parts (MoonFiles' dock and Peek): the install closed them and nothing else would bring them back.
!ifdef RESTART
  !include "${RESTART}"
!else
  !macro RESTART_LOOK
  !macroend
  !macro RESTART_DO
  !macroend
!endif
!insertmacro LOCKED "un."

Function .onInit
  ${IfNot} ${RunningX64}
  ${OrIfNot} ${AtLeastWin10}
    MessageBox MB_OK|MB_ICONSTOP "$(old)" /SD IDOK
    SetErrorLevel 6
    Quit
  ${EndIf}
  SetShellVarContext current
FunctionEnd

Function un.onInit
  SetShellVarContext current
FunctionEnd

Section
  !insertmacro RESTART_LOOK
  Call Closed
  SetOutPath "$INSTDIR"
  ; what stepped aside last time (SetAside), once it no longer runs
  Delete "$INSTDIR\*.exe.old"
  ; what an older version left that this one no longer has
  !insertmacro EACH files AWAY
  Delete "$INSTDIR\uninstall.cmd"
  ClearErrors
  SetOverwrite try
  File /r "${PAYLOAD}\*"
  ${If} ${Errors}
    ; closed a moment ago and already started again (by the guard of a session, by the user): its files were held while they were
    ; written. What is held steps aside, whoever holds it, and all of it is written once more.
    Call SetAside
    !insertmacro EACH files AWAY
    ClearErrors
    File /r "${PAYLOAD}\*"
  ${EndIf}
  ${If} ${Errors}
    SetErrorLevel 7
    Abort
  ${EndIf}
  WriteUninstaller "$INSTDIR\uninstall.exe"
  ; a copy that stepped aside still runs: told to close once more, whatever keeps it running starts the new one in its place
  ${If} ${FileExists} "$INSTDIR\*${EXE}.old"
    ${For} $R7 1 6
      Call SayQuit
      Sleep 300
    ${Next}
  ${EndIf}
!ifdef AFTER
  ; what the app sets up for itself once it is in place (foolmoon.json: afterInstall)
  nsExec::Exec /TIMEOUT=20000 '"$INSTDIR\${EXE}" ${AFTER}'
  Pop $1
!endif
  !insertmacro RESTART_DO

  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegStr HKCU "${KEY}" "DisplayName" "${NAME}"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${KEY}" "Publisher" "FoolMoon"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\${EXE}"
  WriteRegStr HKCU "${KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "URLInfoAbout" "${REPO}"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${KEY}" "EstimatedSize" $0
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1

  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/NOSHORTCUT" $1
  ${If} ${Errors}
    CreateDirectory "$SMPROGRAMS\FoolMoon"
    CreateShortcut "$SMPROGRAMS\FoolMoon\${NAME}.lnk" "$INSTDIR\${EXE}"
    Push $0
    !insertmacro NAMED "$SMPROGRAMS\FoolMoon\${NAME}.lnk"
    Pop $0
  ${EndIf}
  ClearErrors
  ${GetOptions} $0 "/R" $1
  ${IfNot} ${Errors}
    Exec '"$INSTDIR\${EXE}"'
  ${EndIf}
  ClearErrors
SectionEnd

Section Uninstall
  ; the app takes back what it set in Windows: file types, start-up, its line in apps.json, the desktop itself. While its program is
  ; still there under its name: one that will not close steps aside below, and then nothing could take it back
  nsExec::Exec /TIMEOUT=20000 '"$INSTDIR\${EXE}" --leave'
  Pop $0
  Call un.Closed
  ; the one that was open until now may have written some of it again
  ${If} ${FileExists} "$INSTDIR\${EXE}"
    nsExec::Exec /TIMEOUT=20000 '"$INSTDIR\${EXE}" --leave'
    Pop $0
  ${EndIf}
  ; whatever happened above: Windows never starts with a program of this folder as its desktop
  ReadRegStr $0 HKCU "Software\Microsoft\Windows NT\CurrentVersion\Winlogon" "Shell"
  StrLen $1 "$INSTDIR\"
  ${For} $2 0 3
    StrCpy $3 $0 $1 $2
    ${If} $3 == "$INSTDIR\"
      DeleteRegValue HKCU "Software\Microsoft\Windows NT\CurrentVersion\Winlogon" "Shell"
      ${Break}
    ${EndIf}
  ${Next}
  DeleteRegKey HKCU "${KEY}"
  Delete "$SMPROGRAMS\FoolMoon\${NAME}.lnk"
  RMDir "$SMPROGRAMS\FoolMoon"
  Delete "$DESKTOP\${NAME}.lnk"
  !insertmacro EACH files AWAY
  ; folders from the deepest up; one with something of the user's in it stays
  !insertmacro EACH folders RMDir
  Delete "$INSTDIR\*.exe.old"
  Delete "$INSTDIR\files.txt"
  Delete "$INSTDIR\folders.txt"
  Delete "$INSTDIR\uninstall.exe"
  SetOutPath "$TEMP"
  RMDir "$INSTDIR"
  ClearErrors
SectionEnd
