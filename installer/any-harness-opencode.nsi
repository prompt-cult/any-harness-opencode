Unicode True
!include LogicLib.nsh
!include StrFunc.nsh
${StrStr}
${StrRep}
${UnStrRep}

!ifndef VERSION
  !error "VERSION is required"
!endif
!ifndef BINARY_PATH
  !error "BINARY_PATH is required"
!endif
!ifndef OUTFILE
  !error "OUTFILE is required"
!endif

!define WM_SETTINGCHANGE 0x001A

Name "any-harness-opencode"
OutFile "${OUTFILE}"
InstallDir "$PROGRAMFILES64\any-harness-opencode"
RequestExecutionLevel admin
ShowInstDetails show
ShowUninstDetails show

VIProductVersion "${VERSION}.0"
VIAddVersionKey /LANG=1033 "ProductName" "any-harness-opencode"
VIAddVersionKey /LANG=1033 "ProductVersion" "${VERSION}"
VIAddVersionKey /LANG=1033 "CompanyName" "any-harness-opencode contributors"
VIAddVersionKey /LANG=1033 "FileDescription" "any-harness-opencode translating proxy for OpenCode inference"
VIAddVersionKey /LANG=1033 "LegalCopyright" "Apache-2.0"

Function BroadcastEnvironmentChange
  System::Call 'user32::SendMessageTimeout(i 0xffff, i ${WM_SETTINGCHANGE}, i 0, t "Environment", i 0, i 1000, *i .r0)'
FunctionEnd

Function un.BroadcastEnvironmentChange
  System::Call 'user32::SendMessageTimeout(i 0xffff, i ${WM_SETTINGCHANGE}, i 0, t "Environment", i 0, i 1000, *i .r0)'
FunctionEnd

Function AddToPath
  ReadRegStr $0 HKLM "SYSTEM\CurrentControlSet\Control\Session Manager\Environment" "Path"
  ${StrStr} $1 $0 "$INSTDIR"
  ${If} $1 == ""
    ${If} $0 == ""
      StrCpy $0 "$INSTDIR"
    ${Else}
      StrCpy $0 "$0;$INSTDIR"
    ${EndIf}
    WriteRegExpandStr HKLM "SYSTEM\CurrentControlSet\Control\Session Manager\Environment" "Path" $0
    Call BroadcastEnvironmentChange
  ${EndIf}
FunctionEnd

Function un.RemoveFromPath
  ReadRegStr $0 HKLM "SYSTEM\CurrentControlSet\Control\Session Manager\Environment" "Path"
  ${UnStrRep} $1 $0 ";$INSTDIR" ""
  ${UnStrRep} $1 $1 "$INSTDIR;" ""
  ${UnStrRep} $1 $1 "$INSTDIR" ""
  ${If} $1 != $0
    WriteRegExpandStr HKLM "SYSTEM\CurrentControlSet\Control\Session Manager\Environment" "Path" $1
    Call un.BroadcastEnvironmentChange
  ${EndIf}
FunctionEnd

Section "any-harness-opencode" SecMain
  SectionIn RO
  SetOutPath "$INSTDIR"
  File /oname=any-harness-opencode.exe "${BINARY_PATH}"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\any-harness-opencode" "DisplayName" "any-harness-opencode"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\any-harness-opencode" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\any-harness-opencode" "Publisher" "any-harness-opencode contributors"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\any-harness-opencode" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\any-harness-opencode" "UninstallString" '"$INSTDIR\uninstall.exe"'
  Call AddToPath
SectionEnd

Section "Uninstall"
  Call un.RemoveFromPath
  DeleteRegKey HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\any-harness-opencode"
  Delete "$INSTDIR\any-harness-opencode.exe"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
SectionEnd
