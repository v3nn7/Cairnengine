!include "MUI2.nsh"

!ifndef DIST_DIR
  !define DIST_DIR "..\dist\CairnEditor-StoneArch-Windows-x64"
!endif
!ifndef OUT_FILE
  !define OUT_FILE "..\dist\CairnEditor-Preview-Setup-Windows-x64.exe"
!endif
!ifndef VERSION
  !define VERSION "0.1.0-preview"
!endif

!define PRODUCT_NAME "Cairn Editor Preview"
!define PRODUCT_KEY "Software\CairnEditorPreview"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\CairnEditorPreview"

Name "${PRODUCT_NAME}"
OutFile "${OUT_FILE}"
Unicode true
SetCompressor /SOLID lzma
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\Programs\CairnEditorPreview"
!ifndef TEST_PACKAGE
  InstallDirRegKey HKCU "${PRODUCT_KEY}" "InstallDir"
!endif

!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_FUNCTION LaunchDemo
!define MUI_FINISHPAGE_RUN_TEXT "Open Stone Arch in Cairn Editor"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "${DIST_DIR}\LICENSE"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Polish"

Function LaunchDemo
  SetOutPath "$INSTDIR"
  Exec '"$INSTDIR\cairn-editor.exe" --project "$INSTDIR\StoneArch"'
FunctionEnd

Section "Cairn Editor" Main
  SetShellVarContext current
  SetOutPath "$INSTDIR"
  File "${DIST_DIR}\cairn-editor.exe"
  File "${DIST_DIR}\cairn-app.exe"
  File "${DIST_DIR}\LICENSE"
  File "${DIST_DIR}\README.md"
  File "${DIST_DIR}\Otworz Stone Arch.cmd"
  File "${DIST_DIR}\Uruchom Stone Arch.cmd"

  ; Preserve any local edits to the bundled project across reinstalls.
  SetOutPath "$INSTDIR\StoneArch"
  SetOverwrite off
  File /r "${DIST_DIR}\StoneArch\*"
  SetOverwrite on
  SetOutPath "$INSTDIR"
  WriteUninstaller "$INSTDIR\Uninstall.exe"

!ifndef TEST_PACKAGE
  WriteRegStr HKCU "${PRODUCT_KEY}" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${PRODUCT_NAME}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "Cairn Engine Contributors"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\cairn-editor.exe"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '$\"$INSTDIR\Uninstall.exe$\"'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1

  CreateDirectory "$SMPROGRAMS\Cairn Editor Preview"
  CreateShortcut "$SMPROGRAMS\Cairn Editor Preview\Cairn Editor.lnk" "$INSTDIR\cairn-editor.exe"
  CreateShortcut "$SMPROGRAMS\Cairn Editor Preview\Stone Arch.lnk" "$INSTDIR\cairn-editor.exe" '--project "$INSTDIR\StoneArch"'
  CreateShortcut "$SMPROGRAMS\Cairn Editor Preview\Stone Arch Runtime.lnk" "$INSTDIR\cairn-app.exe" '--project "$INSTDIR\StoneArch"'
!endif
SectionEnd

Section "Uninstall"
  SetShellVarContext current
!ifndef TEST_PACKAGE
  Delete "$SMPROGRAMS\Cairn Editor Preview\Cairn Editor.lnk"
  Delete "$SMPROGRAMS\Cairn Editor Preview\Stone Arch.lnk"
  Delete "$SMPROGRAMS\Cairn Editor Preview\Stone Arch Runtime.lnk"
  RMDir "$SMPROGRAMS\Cairn Editor Preview"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "${PRODUCT_KEY}"
!endif

  Delete "$INSTDIR\cairn-editor.exe"
  Delete "$INSTDIR\cairn-app.exe"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\Otworz Stone Arch.cmd"
  Delete "$INSTDIR\Uruchom Stone Arch.cmd"
  Delete "$INSTDIR\Uninstall.exe"
  ; Keep StoneArch in case the user has edited the project.
  RMDir "$INSTDIR"
SectionEnd
