; RustcordiaSetup.exe. It only unpacks: the launcher installs itself, so there is one set of
; install steps to keep right. Built by scripts/release.py.
Unicode true
Target amd64-unicode
!include MUI2.nsh
!include x64.nsh

Name "Rustcordia"
OutFile "${OUT}"
RequestExecutionLevel user
SetCompressor /SOLID lzma
BrandingText "Rustcordia"
VIProductVersion "0.1.0.0"
VIAddVersionKey ProductName "Rustcordia"
VIAddVersionKey FileDescription "Rustcordia Setup"
VIAddVersionKey FileVersion "0.1.0"
VIAddVersionKey CompanyName "saucertru"
VIAddVersionKey LegalCopyright "saucertru, based on Sunbird (EUPL-1.2)"

!define MUI_ICON "assets/rustcordia.ico"
!define MUI_WELCOMEFINISHPAGE_BITMAP "assets/setup.bmp"
!define MUI_WELCOMEPAGE_TITLE "Install Rustcordia"
!define MUI_WELCOMEPAGE_TEXT "Rustcordia adds plugins to Discord Phoenix, Discord's new app. Your account needs access to Phoenix.$\r$\n$\r$\nIt installs just for you, and Discord's own files aren't changed. If Discord is open, quit it first.$\r$\n$\r$\nClient mods are against Discord's Terms of Service, so try it on an alt first."
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_TITLE "Rustcordia is installed"
!define MUI_FINISHPAGE_TEXT "You'll find it in the Start Menu and on your desktop.$\r$\n$\r$\nIn Discord, open User Settings and look for Rustcordia Settings."
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_TEXT "Open Rustcordia"
!define MUI_FINISHPAGE_RUN_FUNCTION Open
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_LANGUAGE "English"

Section
  SetDetailsPrint none
  InitPluginsDir
  SetOutPath "$PLUGINSDIR\files"
  File /r "${FILES}/*"
  SetDetailsPrint both
  DetailPrint "Installing Rustcordia..."
  ClearErrors
  ExecWait '"$PLUGINSDIR\files\rustcordia.exe" --install' $0
  SetOutPath "$TEMP"
  ${If} ${Errors}
  ${OrIf} $0 != 0
    MessageBox MB_OK|MB_ICONSTOP "Rustcordia couldn't be installed. If an antivirus stopped it, check what it says, then run this again." /SD IDOK
    SetErrorLevel 1
    Quit
  ${EndIf}
SectionEnd

Function Open
  Exec '"$LOCALAPPDATA\Rustcordia\rustcordia.exe" --window'
FunctionEnd
