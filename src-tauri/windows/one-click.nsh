Var InstallTools
Var ToolsBox
Var DesktopBox
Var DesktopWanted
Var Interactive

Page custom VidcordSetup VidcordConfirm

Function VidcordSetup
  ${IfThen} $PassiveMode = 1 ${|} Abort ${|}
  !insertmacro MUI_HEADER_TEXT "Install vidcord ${VERSION}" "Video compression on your computer"
  nsDialogs::Create 1018
  Pop $0
  ${IfThen} $0 == error ${|} Quit ${|}
  ${NSD_CreateLabel} 0 4u 100% 12u "Install for your Windows account in"
  Pop $0
  ${NSD_CreateLabel} 0 18u 100% 26u "$INSTDIR"
  Pop $0
  ${NSD_CreateCheckbox} 0 49u 100% 14u "Create a desktop shortcut"
  Pop $DesktopBox
  ${If} $NoShortcutMode = 1
    ShowWindow $DesktopBox ${SW_HIDE}
  ${Else}
    ${NSD_Check} $DesktopBox
  ${EndIf}

  nsExec::ExecToStack '"$SYSDIR\where.exe" /Q ffmpeg.exe'
  Pop $0
  Pop $1
  ${If} $0 = 0
    nsExec::ExecToStack '"$SYSDIR\where.exe" /Q ffprobe.exe'
    Pop $0
    Pop $1
  ${EndIf}
  ${If} $0 != 0
    nsExec::ExecToStack '"$SYSDIR\where.exe" /Q winget.exe'
    Pop $0
    Pop $1
    ${If} $0 = 0
      ${NSD_CreateCheckbox} 0 73u 100% 14u "Install Gyan.FFmpeg with winget (requires internet)"
      Pop $ToolsBox
      ${NSD_CreateLabel} 0 91u 100% 34u "FFmpeg is required to process videos. Selecting this option accepts the package and source agreements. You can also set it up later in vidcord."
      Pop $0
    ${Else}
      ${NSD_CreateLabel} 0 73u 100% 28u "FFmpeg is required to process videos. Open vidcord after installation for setup instructions."
      Pop $0
    ${EndIf}
  ${EndIf}
  nsis_tauri_utils::FindProcessCurrentUser "${MAINBINARYNAME}.exe"
  Pop $0
  ${If} $0 = 0
    ${NSD_CreateLabel} 0 126u 100% 14u "Finish any exports and close vidcord before clicking Install."
    Pop $0
  ${EndIf}
  GetDlgItem $0 $HWNDPARENT 1
  SendMessage $0 ${WM_SETTEXT} 0 "STR:&Install"
  nsDialogs::Show
FunctionEnd

Function VidcordConfirm
  nsis_tauri_utils::FindProcessCurrentUser "${MAINBINARYNAME}.exe"
  Pop $0
  ${If} $0 = 0
    MessageBox MB_OK|MB_ICONINFORMATION "Close vidcord after your exports finish, then click Install."
    Abort
  ${EndIf}
  ${NSD_GetState} $DesktopBox $DesktopWanted
  ${If} $ToolsBox != ""
    ${NSD_GetState} $ToolsBox $InstallTools
  ${EndIf}
  StrCpy $Interactive 1
FunctionEnd
