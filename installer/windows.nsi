Unicode true
!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "LogicLib.nsh"

Name "Jellyfin Client"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\Programs\Jellyfin Client"
RequestExecutionLevel user
SetCompressor /SOLID lzma
!define UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\JellyfinClient"
!define MUI_ICON "..\assets\jellyfin.ico"
!define MUI_UNICON "..\assets\jellyfin.ico"
!define MUI_FINISHPAGE_RUN "$INSTDIR\jellyfin-client.exe"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Var ParentPid
Function .onInit
  ${GetParameters} $0
  ${GetOptions} $0 "/UPDATEPID=" $ParentPid
  ${If} $ParentPid != ""
    System::Call 'kernel32::OpenProcess(i 0x100000, i 0, i $ParentPid) p.r1'
    ${If} $1 != 0
      System::Call 'kernel32::WaitForSingleObject(p r1, i 30000) i.r2'
      System::Call 'kernel32::CloseHandle(p r1)'
      ${If} $2 != 0
        MessageBox MB_ICONSTOP "Close Jellyfin Client and run the installer again."
        Abort
      ${EndIf}
    ${EndIf}
  ${EndIf}
FunctionEnd

Section
  SetOutPath "$INSTDIR"
  File "${PAYLOAD}\jellyfin-client.exe"
  File "${PAYLOAD}\libmpv-2.dll"
  File "${PAYLOAD}\LICENSE"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Jellyfin Client.lnk" "$INSTDIR\jellyfin-client.exe"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayName" "Jellyfin Client"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayIcon" "$INSTDIR\jellyfin-client.exe"
  WriteRegStr HKCU "${UNINSTALL}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKCU "${UNINSTALL}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL}" "NoRepair" 1
  ${If} $ParentPid != ""
    Exec '"$INSTDIR\jellyfin-client.exe"'
  ${EndIf}
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\jellyfin-client.exe"
  Delete "$INSTDIR\libmpv-2.dll"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\Uninstall.exe"
  Delete "$SMPROGRAMS\Jellyfin Client.lnk"
  DeleteRegKey HKCU "${UNINSTALL}"
  RMDir "$INSTDIR"
SectionEnd
