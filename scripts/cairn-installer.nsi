!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "LogicLib.nsh"
!ifndef VERSION
  !error "Run package-windows.ps1; VERSION must match the release workspace."
!endif
!ifndef DIST_DIR
  !error "DIST_DIR must be a freshly staged distribution."
!endif
!ifndef OUT_FILE
  !define OUT_FILE "..\dist\CairnEngine-Setup-${VERSION}.exe"
!endif
!ifndef LICENSE_FILE
  !define LICENSE_FILE "..\LICENSE"
!endif
!define MUI_ICON "..\crates\cairn-hub\assets\cairn-hub.ico"
!define MUI_UNICON "..\crates\cairn-hub\assets\cairn-hub.ico"
!define PRODUCT_KEY "Software\CairnEngine"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\CairnEngine"

Name "Cairn Engine ${VERSION}"
OutFile "${OUT_FILE}"
Unicode True
SetCompressor /SOLID lzma
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\Programs\CairnEngine"
InstallDirRegKey HKCU "${PRODUCT_KEY}" "InstallDir"
VIProductVersion "${VERSION}.0"
VIAddVersionKey /LANG=1033 "ProductName" "Cairn Engine"
VIAddVersionKey /LANG=1033 "FileDescription" "Cairn Engine Windows x64 installer"
VIAddVersionKey /LANG=1033 "LegalCopyright" "Cairn Engine Contributors"
VIAddVersionKey /LANG=1033 "FileVersion" "${VERSION}.0"
VIAddVersionKey /LANG=1033 "ProductVersion" "${VERSION}"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\cairn-hub.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Launch Cairn Hub"

!insertmacro MUI_PAGE_WELCOME
!define MUI_LICENSEPAGE_RADIOBUTTONS
!insertmacro MUI_PAGE_LICENSE "${LICENSE_FILE}"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Polish"

; A silent /PORTABLE extraction uses the same exact release binary, without
; changing the user's registry/shortcuts or touching an existing uninstaller.
Var Portable
Function .onInit
  StrCpy $Portable 0
  ${GetParameters} $0
  ${GetOptions} $0 "/PORTABLE" $1
  ${IfNot} ${Errors}
    StrCpy $Portable 1
  ${EndIf}
FunctionEnd

; Only owned root files are installed/removed; never delete arbitrary DLLs.
!macro RootFiles command dir
  ${command} "${dir}\cairn.exe"
  ${command} "${dir}\cairn-hub.exe"
  ${command} "${dir}\cairn-editor.exe"
  ${command} "${dir}\cairn-app.exe"
  ${command} "${dir}\cairn-server.exe"
  ${command} "${dir}\cairn-mcp.exe"
  ${command} "${dir}\cairn-assets.exe"
  ${command} "${dir}\cairn_base.dll"
  ${command} "${dir}\cairn_components.dll"
  ${command} "${dir}\cairn_scene.dll"
  ${command} "${dir}\cairn_dynamics.dll"
  ${command} "${dir}\cairn_sound.dll"
  ${command} "${dir}\cairn_gameplay.dll"
  ${command} "${dir}\cairn_procedural.dll"
  ${command} "${dir}\cairn_collab.dll"
  ${command} "${dir}\cairn_script_core.dll"
  ${command} "${dir}\cairn_tools.dll"
  ${command} "${dir}\cairn_ui.dll"
  ${command} "${dir}\cairn_render.dll"
  ${command} "${dir}\cairn_crypto.dll"
  ${command} "${dir}\cairn_physics.dll"
  ${command} "${dir}\cairn_audio.dll"
  ${command} "${dir}\cairn_scripting.dll"
  ${command} "${dir}\LICENSE.txt"
  ${command} "${dir}\Inter-OFL.txt"
  ${command} "${dir}\README-Windows.txt"
!macroend

!macro ThirdPartyFiles command dir
  ${command} "${dir}\LICENSE"
  ${command} "${dir}\COPYING.GPL3"
  ${command} "${dir}\README.md"
  ${command} "${dir}\CuNNy-veryfast-SOFT.glsl"
  ${command} "${dir}\CuNNy-faster-SOFT.glsl"
  ${command} "${dir}\CuNNy-fast-SOFT.glsl"
  ${command} "${dir}\CuNNy-2x12-SOFT.glsl"
  ${command} "${dir}\CuNNy-3x12-SOFT.glsl"
  ${command} "${dir}\CuNNy-4x12-SOFT.glsl"
!macroend

Section "Cairn Engine (required)" SecMain
  SectionIn RO
  SetShellVarContext current
  SetOutPath "$INSTDIR"
  !insertmacro RootFiles File "${DIST_DIR}"
!ifdef INCLUDE_MANAGED
  SetOutPath "$INSTDIR\managed"
  File "${DIST_DIR}\managed\Cairn.Managed.Host.dll"
  File "${DIST_DIR}\managed\Cairn.Managed.Host.runtimeconfig.json"
  File "${DIST_DIR}\managed\Cairn.Managed.Host.deps.json"
!endif
  SetOutPath "$INSTDIR\third_party"
  File "${DIST_DIR}\third_party\NOTICES.md"
  SetOutPath "$INSTDIR\third_party\cunny"
  !insertmacro ThirdPartyFiles File "${DIST_DIR}\third_party\cunny"
  SetOutPath "$INSTDIR\examples\salt-upland"
  SetOverwrite off
  File /r "${DIST_DIR}\examples\salt-upland\*"
  SetOverwrite on
  SetOutPath "$INSTDIR"
  ${If} $Portable == 0
    WriteUninstaller "$INSTDIR\Uninstall.exe"
    WriteRegStr HKCU "${PRODUCT_KEY}" "InstallDir" "$INSTDIR"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "Cairn Engine ${VERSION}"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "Cairn Engine Contributors"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\cairn-hub.exe"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '$\"$INSTDIR\Uninstall.exe$\"'
    WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
    WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
    CreateDirectory "$SMPROGRAMS\Cairn Engine"
    CreateShortcut "$SMPROGRAMS\Cairn Engine\Cairn Hub.lnk" "$INSTDIR\cairn-hub.exe"
    CreateShortcut "$SMPROGRAMS\Cairn Engine\Cairn Editor.lnk" "$INSTDIR\cairn-editor.exe"
    CreateShortcut "$SMPROGRAMS\Cairn Engine\Salt Upland.lnk" "$INSTDIR\cairn-editor.exe" '--project "$INSTDIR\examples\salt-upland"'
    CreateShortcut "$SMPROGRAMS\Cairn Engine\Uninstall Cairn Engine.lnk" "$INSTDIR\Uninstall.exe"
    CreateShortcut "$DESKTOP\Cairn Hub.lnk" "$INSTDIR\cairn-hub.exe"
  ${EndIf}
SectionEnd

!macro UpdateCliPath Action
  InitPluginsDir
  SetOutPath "$PLUGINSDIR"
  File /oname=cli-user-path.ps1 "${__FILEDIR__}\cli-user-path.ps1"
  nsExec::ExecToLog '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoLogo -NoProfile -NonInteractive -File "$PLUGINSDIR\cli-user-path.ps1" -Action ${Action} -InstallDirectory "$INSTDIR"'
  Pop $0
  ${If} $0 == 0
    SendMessage 0xffff 0x001A 0 "STR:Environment" /TIMEOUT=2000
  ${Else}
    DetailPrint "Current-user PATH was not updated. The CLI is available at $INSTDIR\cairn.exe."
  ${EndIf}
  SetOutPath "$INSTDIR"
!macroend

Section /o "Add Cairn CLI to my user PATH" SecCliPath
  ${If} $Portable == 0
    !insertmacro UpdateCliPath Add
  ${EndIf}
SectionEnd

Section "Uninstall"
  ReadRegStr $0 HKCU "${PRODUCT_KEY}" "CliPathEntry"
  ${If} $0 != ""
    !insertmacro UpdateCliPath Remove
  ${EndIf}
  SetShellVarContext current
  Delete "$DESKTOP\Cairn Hub.lnk"
  Delete "$SMPROGRAMS\Cairn Engine\Cairn Hub.lnk"
  Delete "$SMPROGRAMS\Cairn Engine\Cairn Editor.lnk"
  Delete "$SMPROGRAMS\Cairn Engine\Salt Upland.lnk"
  Delete "$SMPROGRAMS\Cairn Engine\Uninstall Cairn Engine.lnk"
  RMDir "$SMPROGRAMS\Cairn Engine"
  !insertmacro RootFiles Delete "$INSTDIR"
  Delete "$INSTDIR\managed\Cairn.Managed.Host.dll"
  Delete "$INSTDIR\managed\Cairn.Managed.Host.runtimeconfig.json"
  Delete "$INSTDIR\managed\Cairn.Managed.Host.deps.json"
  RMDir "$INSTDIR\managed"
  Delete "$INSTDIR\third_party\NOTICES.md"
  !insertmacro ThirdPartyFiles Delete "$INSTDIR\third_party\cunny"
  RMDir "$INSTDIR\third_party\cunny"
  RMDir "$INSTDIR\third_party"
  Delete "$INSTDIR\Uninstall.exe"
  ; The example can be edited and saved. Keep it, and any unrelated user files.
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "${PRODUCT_KEY}"
SectionEnd
