; The installers' dark window, shared by kit/setup.nsi and the launcher's own installer (src-tauri/installer-hooks.nsh).
; Included once, before the pages. !insertmacro DARK_WINDOW "" and, for an uninstaller, "un."
;   DarkFrame   the window itself and its buttons     MUI_CUSTOMFUNCTION_GUIINIT / _UNGUIINIT
;   DarkPage    what is on the page now               MUI_PAGE_CUSTOMFUNCTION_SHOW

!define DARK_GROUND 151110
!define DARK_INK F5EEEE

!macro DARK_WINDOW un
Function ${un}DarkFrame
  Push $0
  Push $1
  System::Call 'uxtheme::#135(i 2)' ; the dark parts of the system's own controls (Windows 10 1903 and later; nothing before)
  System::Call 'dwmapi::DwmSetWindowAttribute(p $HWNDPARENT, i 20, *i 1, i 4)'
  System::Call 'dwmapi::DwmSetWindowAttribute(p $HWNDPARENT, i 35, *i 0x101115, i 4)' ; the title bar and its words (Windows 11)
  System::Call 'dwmapi::DwmSetWindowAttribute(p $HWNDPARENT, i 36, *i 0xEEEEF5, i 4)'
  SetCtlColors $HWNDPARENT ${DARK_INK} ${DARK_GROUND}
  !insertmacro DARK_BUTTON 1
  !insertmacro DARK_BUTTON 2
  !insertmacro DARK_BUTTON 3
  !insertmacro DARK_NO_LINE 1035
  !insertmacro DARK_NO_LINE 1036
  !insertmacro DARK_NO_LINE 1045
  !insertmacro DARK_NO_LINE 1256
  !insertmacro DARK_NO_LINE 1028
  Pop $1
  Pop $0
FunctionEnd

Function ${un}DarkPage
  Push $0
  Push $1
  Push $2
  Push $3
  FindWindow $0 "#32770" "" $HWNDPARENT
  SetCtlColors $0 ${DARK_INK} ${DARK_GROUND}
  StrCpy $1 0
  dark_next:
    FindWindow $1 "" "" $0 $1
    IntPtrCmp $1 0 dark_end
    System::Call 'user32::GetClassNameW(p r1, w .r2, i 64)'
    StrCmp $2 "msctls_progress32" dark_bar
    StrCmp $2 "Button" dark_button
    StrCmp $2 "RichEdit20W" dark_next
    StrCmp $2 "RichEdit20A" dark_next
    SetCtlColors $1 ${DARK_INK} ${DARK_GROUND}
    Goto dark_next
  dark_bar:
    System::Call 'uxtheme::SetWindowTheme(p r1, w "", w "")'
    System::Call 'user32::GetWindowLongW(p r1, i -20) i .r3'
    IntOp $3 $3 & 0xFFFDFFFF ; no sunken edge
    System::Call 'user32::SetWindowLongW(p r1, i -20, i r3)'
    SendMessage $1 0x409 0 0x3A30E5  ; PBM_SETBARCOLOR, the red of the mark
    SendMessage $1 0x2001 0 0x24282E ; PBM_SETBKCOLOR
    Goto dark_next
  dark_button:
    ; a box to tick writes its words in the theme's own black: without the theme they take the page's colour
    System::Call 'user32::GetWindowLongW(p r1, i -16) i .r3'
    IntOp $3 $3 & 0xF
    IntCmp $3 2 0 dark_push
      System::Call 'uxtheme::SetWindowTheme(p r1, w "", w "")'
      SetCtlColors $1 ${DARK_INK} ${DARK_GROUND}
      Goto dark_next
    dark_push:
      System::Call 'uxtheme::#133(p r1, i 1)'
      System::Call 'uxtheme::SetWindowTheme(p r1, w "DarkMode_Explorer", p 0)'
      Goto dark_next
  dark_end:
  Pop $3
  Pop $2
  Pop $1
  Pop $0
FunctionEnd
!macroend

!macro DARK_BUTTON ID
  GetDlgItem $0 $HWNDPARENT ${ID}
  SetCtlColors $0 ${DARK_INK} ${DARK_GROUND} ; what shows at its round corners
  System::Call 'uxtheme::#133(p r0, i 1)'
  System::Call 'uxtheme::SetWindowTheme(p r0, w "DarkMode_Explorer", p 0)'
!macroend

; the grey lines under the header and over the buttons: out of the window, as the pages show and hide them themselves
!macro DARK_NO_LINE ID
  GetDlgItem $0 $HWNDPARENT ${ID}
  System::Call 'user32::SetWindowPos(p r0, p 0, i -4000, i -4000, i 0, i 0, i 0x15)'
!macroend

; a box to tick on the last page, whose dialog is made by MUI
!macro DARK_CHECK HANDLE
  System::Call 'uxtheme::SetWindowTheme(p ${HANDLE}, w "", w "")'
  SetCtlColors ${HANDLE} ${DARK_INK} ${DARK_GROUND}
!macroend
