Unicode true
RequestExecutionLevel user
Name "Space Browser Developer Preview"
InstallDir "$LOCALAPPDATA\Programs\Space Browser"
SetCompressor zlib
CRCCheck force
ShowInstDetails show
ShowUninstDetails show
BrandingText "SpaceCorps"
!include "x64.nsh"
!define APPKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\SpaceCorps.SpaceBrowser"
!define APPDIR "$LOCALAPPDATA\Programs\Space Browser"
!define SHORTCUT "$SMPROGRAMS\Space Browser.lnk"
!ifndef VERSION
!error "Explicit immutable release version required."
!endif
VIProductVersion "${VERSION}.0"
VIAddVersionKey /LANG=1033 "ProductName" "Space Browser"
VIAddVersionKey /LANG=1033 "CompanyName" "SpaceCorps"
VIAddVersionKey /LANG=1033 "FileDescription" "Space Browser Developer Preview Setup"
VIAddVersionKey /LANG=1033 "FileVersion" "${VERSION}.0"
VIAddVersionKey /LANG=1033 "ProductVersion" "${VERSION}"
!ifdef EXPORT_UNINSTALLER
 OutFile "not-for-release-uninstaller-export.exe"
!else
 !ifndef IMPORT_SIGNED_UNINSTALLER
  !error "Imported signed uninstaller required for final Setup."
 !endif
 OutFile "setup-unsigned.exe"
!endif

Page instfiles
UninstPage uninstConfirm
UninstPage instfiles

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "This preview requires a 64-bit Windows system."
    Abort
  ${EndIf}
  SetShellVarContext current
  SetRegView 64
  StrCmp $INSTDIR "${APPDIR}" +3
    MessageBox MB_ICONSTOP "Unsupported installation directory."
    Abort
  IfFileExists "${APPDIR}\*.*" 0 +3
    MessageBox MB_ICONSTOP "An existing installation or files remain. Remove the existing version before installing this preview."
    Abort
  ReadRegStr $0 HKCU "${APPKEY}" "InstallLocation"
  StrCmp $0 "" +3
    MessageBox MB_ICONSTOP "An existing registration remains. Uninstall the registered application first."
    Abort
  IfFileExists "${SHORTCUT}" 0 +3
    MessageBox MB_ICONSTOP "An existing shortcut remains. Resolve it before installing."
    Abort
FunctionEnd

Section "Space Browser (required)"
  SetShellVarContext current
  SetRegView 64
  SetOutPath "$INSTDIR"
  SetOverwrite off
  File "payload\space-browser.exe"
  File "payload\README.md"
  File "payload\THIRD_PARTY_NOTICES.md"
  File "payload\WHATWG-NOTICE.md"
  File "payload\WHATWG-BSD-3-Clause.txt"
  File "payload\RUST_STDLIB_COPYRIGHT.html"
  File "payload\BUILDINFO.json"
  File "payload\SIGNING.json"
  File "payload\NSIS-COPYING.txt"
!ifdef EXPORT_UNINSTALLER
  WriteUninstaller "$INSTDIR\uninstall.exe"
!else
  File "uninstall.exe"
!endif
  CreateShortCut "${SHORTCUT}" "$INSTDIR\space-browser.exe"
  WriteRegStr HKCU "${APPKEY}" "DisplayName" "Space Browser Developer Preview"
  WriteRegStr HKCU "${APPKEY}" "Publisher" "SpaceCorps"
  WriteRegStr HKCU "${APPKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${APPKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${APPKEY}" "DisplayIcon" "$INSTDIR\space-browser.exe"
  WriteRegStr HKCU "${APPKEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "${APPKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${APPKEY}" "NoRepair" 1
SectionEnd

!ifdef EXPORT_UNINSTALLER
; Export only, never execute the generated outer artifact. The final compiler
; pass imports the independently signed and trusted exact uninstaller.
!uninstfinalize 'cmd /D /C copy /Y "%1" "uninstall.exe" >nul' = 0

Function un.onInit
  SetShellVarContext current
  SetRegView 64
  StrCmp $INSTDIR "${APPDIR}" +3
    MessageBox MB_ICONSTOP "Unexpected installation directory."
    Abort
  ReadRegStr $0 HKCU "${APPKEY}" "InstallLocation"
  StrCmp $0 "${APPDIR}" +3
    MessageBox MB_ICONSTOP "Application registration mismatch."
    Abort
FunctionEnd

Section "Uninstall"
  SetShellVarContext current
  SetRegView 64
  ; Only exact installed files; no recursive removal, no arbitrary user data.
  Delete "$INSTDIR\space-browser.exe"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\THIRD_PARTY_NOTICES.md"
  Delete "$INSTDIR\WHATWG-NOTICE.md"
  Delete "$INSTDIR\WHATWG-BSD-3-Clause.txt"
  Delete "$INSTDIR\RUST_STDLIB_COPYRIGHT.html"
  Delete "$INSTDIR\BUILDINFO.json"
  Delete "$INSTDIR\SIGNING.json"
  Delete "$INSTDIR\NSIS-COPYING.txt"
  Delete "${SHORTCUT}"
  DeleteRegKey HKCU "${APPKEY}"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
SectionEnd
!endif
