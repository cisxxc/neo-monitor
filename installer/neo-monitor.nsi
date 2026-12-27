; Neo Monitor installer (NSIS 3).
; Build the program first, then run:  makensis installer/neo-monitor.nsi
; Option:  -DEXE=path\to\neo-monitor.exe
; Silent use:  setup.exe /S      and   uninstall.exe /S

Unicode true
ManifestDPIAware true
SetCompressor /SOLID lzma

!ifndef EXE
  !define EXE "..\target\release\neo-monitor.exe"
!endif
; The version always comes from the program itself.
!getdllversion "${EXE}" V_
!define VERSION "${V_1}.${V_2}.${V_3}"
!define NAME "Neo Monitor"
Var PawnText
Var PawnLink
Var WasRunning
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\NeoMonitor"

!include MUI2.nsh
!include x64.nsh
!include WinVer.nsh
!include LogicLib.nsh
!include FileFunc.nsh

Name "${NAME}"
OutFile "neo-monitor-${VERSION}-setup.exe"
RequestExecutionLevel admin
BrandingText "${NAME} ${VERSION}"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${NAME}"
VIAddVersionKey "FileDescription" "${NAME} installer"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" ""

!define MUI_ICON "..\assets\icon.ico"
!define MUI_UNICON "..\assets\icon.ico"
!define MUI_WELCOMEFINISHPAGE_BITMAP "sidebar.bmp"
!define MUI_ABORTWARNING
!define MUI_WELCOMEPAGE_TEXT "This installs ${NAME} ${VERSION}, which shows your PC's temperatures, power and usage on a Stream Deck Neo.$\r$\n$\r$\nIf ${NAME} is running, it will be closed. Your settings are kept."
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\neo-monitor.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Start ${NAME} now"
!define MUI_PAGE_CUSTOMFUNCTION_PRE CheckPawnIO
!define MUI_FINISHPAGE_TEXT "$PawnText"
!define MUI_FINISHPAGE_LINK "$PawnLink"
!define MUI_FINISHPAGE_LINK_LOCATION "https://pawnio.eu"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"


; Asks a running copy to quit, which also hands the deck back. A copy that doesn't answer, or whose
; window can't be seen from here (another user's session), is ended instead.
!macro CloseApp
  StrCpy $WasRunning 0
  FindWindow $0 "NeoMonitorWindow"
  ${If} $0 <> 0
    StrCpy $WasRunning 1
    DetailPrint "Closing ${NAME}"
    SendMessage $0 0x10 0 0 /TIMEOUT=2000
  ${EndIf}
  StrCpy $1 0
  ${DoWhile} $1 < 50
    !insertmacro IsLocked $0
    ${If} $0 = 0
    ${OrIf} $WasRunning = 0
      ${ExitDo}
    ${EndIf}
    Sleep 100
    IntOp $1 $1 + 1
  ${Loop}
  ${If} $0 <> 0
    StrCpy $WasRunning 1
    DetailPrint "Ending ${NAME}"
    nsExec::Exec '"$WINDIR\System32\taskkill.exe" /F /IM neo-monitor.exe'
    Pop $0
    Sleep 1000
  ${EndIf}
!macroend

; Windows won't open a running program for writing.
!macro IsLocked RESULT
  StrCpy ${RESULT} 0
  ${If} ${FileExists} "$INSTDIR\neo-monitor.exe"
    ClearErrors
    FileOpen $2 "$INSTDIR\neo-monitor.exe" a
    ${If} ${Errors}
      StrCpy ${RESULT} 1
    ${Else}
      FileClose $2
    ${EndIf}
  ${EndIf}
!macroend

Section "${NAME} (required)" SecMain
  SectionIn RO
  !insertmacro CloseApp
  SetOutPath "$INSTDIR"
  SetOverwrite on
  ClearErrors
  File "/oname=neo-monitor.exe" "${EXE}"
  ${If} ${Errors}
    MessageBox MB_ICONSTOP|MB_OK "${NAME} could not be replaced. Quit it from its icon near the clock, then run this again." /SD IDOK
    SetErrorLevel 2
    Abort
  ${EndIf}
  File "/oname=LICENSE.txt" "..\LICENSE"
  File "..\THIRD-PARTY.txt"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  SetShellVarContext all
  CreateShortcut "$SMPROGRAMS\${NAME}.lnk" "$INSTDIR\neo-monitor.exe"

  WriteRegStr HKLM "${KEY}" "DisplayName" "${NAME}"
  WriteRegStr HKLM "${KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "${KEY}" "Publisher" "${NAME}"
  WriteRegStr HKLM "${KEY}" "DisplayIcon" "$INSTDIR\neo-monitor.exe"
  WriteRegStr HKLM "${KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "${KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKLM "${KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKLM "${KEY}" "NoModify" 1
  WriteRegDWORD HKLM "${KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKLM "${KEY}" "EstimatedSize" $0
SectionEnd

Section "Start with Windows" SecAuto
  DetailPrint "Adding automatic start"
  StrCpy $1 0
  ${Do}
    ExecWait '"$INSTDIR\neo-monitor.exe" --autostart-on' $0
    IntOp $1 $1 + 1
    ${If} $0 = 0
    ${OrIf} $1 >= 5
      ${ExitDo}
    ${EndIf}
    Sleep 1500 ; Task Scheduler may be busy
  ${Loop}
  ${If} $0 <> 0
    DetailPrint "Automatic start could not be added; you can turn it on from the tray menu"
  ${EndIf}
SectionEnd

Section "-Finish"
  ; A silent update puts things back as they were.
  ${If} ${Silent}
  ${AndIf} $WasRunning = 1
    Exec '"$INSTDIR\neo-monitor.exe"'
  ${EndIf}
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecMain} "The program and its Start menu shortcut."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecAuto} "Starts at sign-in without an administrator prompt. You can change this later from the tray menu."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Function .onInit
  ${IfNot} ${RunningX64}
  ${OrIfNot} ${AtLeastWin10}
    MessageBox MB_ICONSTOP|MB_OK "${NAME} needs 64-bit Windows 10 or 11." /SD IDOK
    SetErrorLevel 3
    Abort
  ${EndIf}
  SetRegView 64
  ${DisableX64FSRedirection}
  StrCpy $INSTDIR "$PROGRAMFILES64\${NAME}"
  ; When updating, leave automatic start off if the user had turned it off.
  ReadRegStr $0 HKLM "${KEY}" "DisplayVersion"
  ${If} $0 != ""
  ${AndIfNot} ${FileExists} "$WINDIR\System32\Tasks\${NAME}"
    !insertmacro UnselectSection ${SecAuto}
  ${EndIf}
FunctionEnd

Function CheckPawnIO
  ReadRegStr $0 HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\PawnIO" "DisplayVersion"
  SetRegView 32
  ReadRegStr $1 HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\PawnIO" "DisplayVersion"
  SetRegView 64
  ${If} "$0$1" == ""
    StrCpy $PawnText "${NAME} is installed.$\r$\n$\r$\nOne more step: CPU temperature and power need the free PawnIO driver, which isn't on this PC yet. Everything else works without it."
    StrCpy $PawnLink "Get PawnIO (pawnio.eu)"
  ${Else}
    StrCpy $PawnText "${NAME} is installed. Look for its dial icon near the clock.$\r$\n$\r$\nQuit Elgato's Stream Deck app first if it is running, because only one program can use the deck."
    StrCpy $PawnLink ""
  ${EndIf}
FunctionEnd

Function un.onInit
  SetRegView 64
  ${DisableX64FSRedirection}
FunctionEnd

Section "Uninstall"
  !insertmacro CloseApp
  ${If} ${FileExists} "$WINDIR\System32\Tasks\${NAME}"
    DetailPrint "Removing automatic start"
    nsExec::Exec '"$WINDIR\System32\schtasks.exe" /Delete /TN "${NAME}" /F'
    Pop $0
  ${EndIf}

  ; Only files this installer or the program created, never the whole folder blindly.
  Delete /REBOOTOK "$INSTDIR\neo-monitor.exe"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\THIRD-PARTY.txt"
  Delete "$INSTDIR\task.xml"
  Delete "$INSTDIR\uninstall.exe"
  RMDir /REBOOTOK "$INSTDIR"

  SetShellVarContext all
  Delete "$SMPROGRAMS\${NAME}.lnk"
  SetShellVarContext current
  Delete "$APPDATA\${NAME}\settings.ini"
  RMDir "$APPDATA\${NAME}"

  DeleteRegKey HKLM "${KEY}"
SectionEnd
