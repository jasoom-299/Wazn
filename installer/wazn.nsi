Unicode true
ManifestDPIAware true
!include "MUI2.nsh"
!include "x64.nsh"
Name "Wazn"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\Wazn"
RequestExecutionLevel user
SetCompressor /SOLID lzma
SetCompressorDictSize 64
VIProductVersion "1.0.0.0"
VIAddVersionKey "ProductName" "Wazn"
VIAddVersionKey "FileDescription" "Wazn Setup"
VIAddVersionKey "FileVersion" "1.0.0"
VIAddVersionKey "LegalCopyright" "Wazn"
!define MUI_ICON "${SRC}/assets/icon.ico"
!define MUI_UNICON "${SRC}/assets/icon.ico"
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Wazn"
!define MUI_FINISHPAGE_RUN "$INSTDIR\Wazn.exe"
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Arabic"
LangString NEEDX64 ${LANG_ENGLISH} "Wazn needs 64-bit Windows 10 or 11."
LangString NEEDX64 ${LANG_ARABIC} "وزن يحتاج ويندوز 10 أو 11 بنسخة 64 بت."
LangString KEEP ${LANG_ENGLISH} "Delete your Wazn settings and presets too? Your clips are never deleted."
LangString KEEP ${LANG_ARABIC} "تبي نمسح إعداداتك ووزنياتك بعد؟ لقطاتك ما تنمسح أبد."

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "$(NEEDX64)"
    Abort
  ${EndIf}
FunctionEnd

Section
  SetOutPath "$INSTDIR"
  ${If} ${FileExists} "$INSTDIR\Wazn.exe"
    ExecWait '"$INSTDIR\Wazn.exe" --quit'
    Sleep 600
  ${EndIf}
  File "${BIN}/Wazn.exe"
  File "${BIN}/WebView2Loader.dll"
  File "${BIN}/wazn-clip.exe"
  SetOutPath "$INSTDIR\licenses"
  File "${SRC}/installer/licenses/*.txt"
  SetOutPath "$INSTDIR"
  CreateShortcut "$SMPROGRAMS\Wazn.lnk" "$INSTDIR\Wazn.exe"
  CreateShortcut "$DESKTOP\Wazn.lnk" "$INSTDIR\Wazn.exe"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr HKCU "${KEY}" "DisplayName" "Wazn"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "1.0.0"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\Wazn.exe"
  WriteRegStr HKCU "${KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
  WriteRegDWORD HKCU "${KEY}" "EstimatedSize" 43000
SectionEnd

Section "Uninstall"
  ExecWait '"$INSTDIR\Wazn.exe" --quit'
  ExecWait '"$INSTDIR\Wazn.exe" --reset'
  Sleep 400
  Delete "$INSTDIR\Wazn.exe"
  Delete "$INSTDIR\WebView2Loader.dll"
  Delete "$INSTDIR\wazn-clip.exe"
  Delete "$INSTDIR\licenses\*.txt"
  RMDir "$INSTDIR\licenses"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Wazn.lnk"
  Delete "$DESKTOP\Wazn.lnk"
  DeleteRegKey HKCU "${KEY}"
  RMDir /r "$LOCALAPPDATA\Wazn\web"
  RMDir "$LOCALAPPDATA\Wazn"
  MessageBox MB_YESNO|MB_DEFBUTTON2 "$(KEEP)" /SD IDNO IDNO done
    RMDir /r "$APPDATA\Wazn"
  done:
SectionEnd
