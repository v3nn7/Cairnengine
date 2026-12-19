!include "MUI2.nsh"

; ---------------------------------------------------------------------------
; Cairn Engine Windows Installer (NSIS)
; ---------------------------------------------------------------------------

!ifndef VERSION
  !define VERSION "0.1.0"
!endif

!ifndef DIST_DIR
  !define DIST_DIR "..\dist\cairn-windows-x86_64"
!endif

!ifndef OUT_FILE
  !define OUT_FILE "..\dist\CairnEngine-Setup-${VERSION}.exe"
!endif

!ifndef LICENSE_FILE
  !define LICENSE_FILE "..\LICENSE"
!endif

Name "Cairn Engine ${VERSION}"
OutFile "${OUT_FILE}"
Unicode True
SetCompressor /SOLID lzma

; Per-user install (no admin UAC required)
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\Programs\CairnEngine"
InstallDirRegKey HKCU "Software\CairnEngine" "InstallDir"

; Modern UI configuration
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\cairn-hub.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Launch Cairn Hub"

!insertmacro MUI_PAGE_WELCOME
!define MUI_LICENSEPAGE_RADIOBUTTONS
!insertmacro MUI_PAGE_LICENSE "${LICENSE_FILE}"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Polish"

Section "Cairn Engine (required)" SecMain
  SectionIn RO
  SetOutPath "$INSTDIR"

  File "${DIST_DIR}\cairn-editor.exe"
  File "${DIST_DIR}\cairn-hub.exe"
  File "${DIST_DIR}\cairn-app.exe"
  File "${DIST_DIR}\cairn-mcp.exe"
  File "${DIST_DIR}\*.dll"
  File "/oname=LICENSE.txt" "${LICENSE_FILE}"

  ; Remember install path
  WriteRegStr HKCU "Software\CairnEngine" "InstallDir" "$INSTDIR"

  ; Uninstaller
  WriteUninstaller "$INSTDIR\Uninstall.exe"

  ; Add/Remove Programs metadata
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\CairnEngine" "DisplayName" "Cairn Engine ${VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\CairnEngine" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\CairnEngine" "Publisher" "Cairn Engine Contributors"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\CairnEngine" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\CairnEngine" "UninstallString" "$\"$INSTDIR\Uninstall.exe$\""
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\CairnEngine" "NoModify" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\CairnEngine" "NoRepair" 1

  ; Start Menu shortcuts
  CreateDirectory "$SMPROGRAMS\Cairn Engine"
  CreateShortcut "$SMPROGRAMS\Cairn Engine\Cairn Hub.lnk" "$INSTDIR\cairn-hub.exe"
  CreateShortcut "$SMPROGRAMS\Cairn Engine\Cairn Editor.lnk" "$INSTDIR\cairn-editor.exe"
  CreateShortcut "$SMPROGRAMS\Cairn Engine\Uninstall Cairn Engine.lnk" "$INSTDIR\Uninstall.exe"

  ; Desktop shortcut
  CreateShortcut "$DESKTOP\Cairn Hub.lnk" "$INSTDIR\cairn-hub.exe"
SectionEnd

Section "Uninstall"
  Delete "$DESKTOP\Cairn Hub.lnk"
  RMDir /r "$SMPROGRAMS\Cairn Engine"

  Delete "$INSTDIR\cairn-editor.exe"
  Delete "$INSTDIR\cairn-hub.exe"
  Delete "$INSTDIR\cairn-app.exe"
  Delete "$INSTDIR\cairn-mcp.exe"
  Delete "$INSTDIR\*.dll"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"

  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\CairnEngine"
  DeleteRegKey HKCU "Software\CairnEngine"
SectionEnd
