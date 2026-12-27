!include LogicLib.nsh

!macro VidcordOpenWith EXT
  ; Restore only defaults owned by our old installer. Never touch UserChoice.
  ReadRegStr $0 HKCU "Software\Classes\Video\shell\open\command" ""
  ${If} $0 == "$INSTDIR\vidcord.exe $\"%1$\""
  ${OrIf} $0 == "$\"$INSTDIR\vidcord.exe$\" $\"%1$\""
    ReadRegStr $0 HKCU "Software\Classes\.${EXT}" ""
    ${If} $0 == "Video"
      ReadRegStr $0 HKCU "Software\Classes\.${EXT}" "Video_backup"
      ${If} $0 == ""
      ${OrIf} $0 == "Video"
        DeleteRegValue HKCU "Software\Classes\.${EXT}" ""
      ${Else}
        WriteRegStr HKCU "Software\Classes\.${EXT}" "" "$0"
      ${EndIf}
    ${EndIf}
    DeleteRegValue HKCU "Software\Classes\.${EXT}" "Video_backup"
  ${EndIf}
  WriteRegStr HKCU "Software\Classes\.${EXT}\OpenWithProgids" "vidcord.Native.Video" ""
  ClearErrors
!macroend

!macro VidcordRemoveOpenWith EXT
  DeleteRegValue HKCU "Software\Classes\.${EXT}\OpenWithProgids" "vidcord.Native.Video"
  ClearErrors
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; Only discard vidcord's retired embedded browser profile, never the
  ; install directory (it can also contain settings, reports and user files).
!ifdef VIDCORD_ONE_CLICK
  System::Call 'kernel32::GetFileAttributesW(w "$LOCALAPPDATA\com.cyroz1.vidcord") i.r0'
  IntOp $0 $0 & 0x400
  ${If} $0 == 0
    System::Call 'kernel32::GetFileAttributesW(w "$LOCALAPPDATA\com.cyroz1.vidcord\EBWebView") i.r0'
    IntOp $0 $0 & 0x400
    ${If} $0 == 0
      RMDir /r "$LOCALAPPDATA\com.cyroz1.vidcord\EBWebView"
    ${EndIf}
  ${EndIf}
  ; Retire the side-by-side prototype only at its dedicated per-user path.
  System::Call 'kernel32::GetFileAttributesW(w "$LOCALAPPDATA\Programs\Vidcord Rust") i.r0'
  IntOp $0 $0 & 0x400
  ${If} $0 == 0
    IfFileExists "$LOCALAPPDATA\Programs\Vidcord Rust\vidcord-native.exe" 0 prototype_done
    Delete "$SMPROGRAMS\Vidcord Rust.lnk"
    Delete "$DESKTOP\Vidcord Rust.lnk"
    Delete "$LOCALAPPDATA\Programs\Vidcord Rust\vidcord-native.exe"
    RMDir "$LOCALAPPDATA\Programs\Vidcord Rust"
  ${EndIf}
prototype_done:
  DeleteRegKey HKCU "Software\Classes\Directory\shell\vidcord.Native"
  WriteRegStr HKCU "Software\Classes\vidcord.Native.Video" "" "vidcord"
  WriteRegStr HKCU "Software\Classes\vidcord.Native.Video\shell\open\command" "" "$\"$INSTDIR\vidcord.exe$\" $\"%1$\""
  ClearErrors
!endif
  IfSilent vidcord_ffmpeg_done 0

!ifdef VIDCORD_ONE_CLICK
  StrCmp $Interactive 1 0 vidcord_ffmpeg_done
  StrCmp $InstallTools 1 0 vidcord_ffmpeg_done
!else
  nsExec::ExecToStack '"$SYSDIR\where.exe" ffmpeg'
  Pop $0
  Pop $1
  ${If} $0 == 0
    nsExec::ExecToStack '"$SYSDIR\where.exe" ffprobe'
    Pop $0
    Pop $1
    ${If} $0 == 0
      DetailPrint "FFmpeg and ffprobe already available on PATH"
      Goto vidcord_ffmpeg_done
    ${EndIf}
  ${EndIf}

  nsExec::ExecToStack '"$SYSDIR\where.exe" winget'
  Pop $0
  Pop $1
  ${If} $0 != 0
    MessageBox MB_OK|MB_ICONEXCLAMATION \
      "FFmpeg was not found, and winget is not available to install it automatically.$\r$\n$\r$\nvidcord will show FFmpeg setup options on first launch."
    Goto vidcord_ffmpeg_done
  ${EndIf}

  MessageBox MB_YESNO|MB_ICONQUESTION \
    "FFmpeg is required for vidcord compression.$\r$\n$\r$\nInstall FFmpeg now with winget? This requires an internet connection and installs the Gyan.FFmpeg system package." \
    /SD IDNO IDNO vidcord_ffmpeg_done

!endif
  DetailPrint "Installing FFmpeg with winget"
  nsExec::ExecToLog '"$SYSDIR\cmd.exe" /C winget install --id Gyan.FFmpeg --exact --accept-package-agreements --accept-source-agreements --silent'
  Pop $0
  ${If} $0 != 0
    MessageBox MB_OK|MB_ICONEXCLAMATION \
      "FFmpeg installation did not finish successfully.$\r$\n$\r$\nvidcord will show FFmpeg setup options on first launch."
  ${EndIf}

vidcord_ffmpeg_done:
  WriteRegStr HKCU "Software\Classes\Directory\shell\vidcord" "" "Import folder in vidcord"
  WriteRegStr HKCU "Software\Classes\Directory\shell\vidcord" "Icon" "$INSTDIR\vidcord.exe"
  WriteRegStr HKCU "Software\Classes\Directory\shell\vidcord\command" "" "$\"$INSTDIR\vidcord.exe$\" $\"%1$\""
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  DeleteRegKey HKCU "Software\Classes\vidcord.Native.Video"
  DeleteRegKey HKCU "Software\Classes\Directory\shell\vidcord"
!macroend
