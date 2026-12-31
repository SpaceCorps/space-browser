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
!include "FileFunc.nsh"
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
VIAddVersionKey /LANG=1033 "LegalCopyright" "Copyright SpaceCorps"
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

# Inspect the object itself, including dangling reparse points. Missing is
# accepted only for ERROR_FILE_NOT_FOUND or ERROR_PATH_NOT_FOUND.
!macro PathChecks PREFIX
Function ${PREFIX}CheckAncestors
  Pop $0
  StrCpy $4 "ok"
  StrCpy $5 "leaf"
path_loop:
  StrCmp $0 "" path_done
  System::Call 'kernel32::GetFileAttributesW(w r0) i .r1 ?e'
  Pop $2
  IntCmp $1 -1 path_missing path_existing path_existing
path_missing:
  IntCmp $2 2 path_parent
  IntCmp $2 3 path_parent
  Goto path_fail
path_existing:
  IntOp $2 $1 & 0x400
  IntCmp $2 0 0 path_fail path_fail
  StrCmp $5 "leaf" path_parent
  IntOp $2 $1 & 0x10
  IntCmp $2 0 path_fail path_parent path_parent
path_parent:
  StrLen $2 $0
  IntCmp $2 3 path_done
  !if "${PREFIX}" == "un."
    ${un.GetParent} "$0" $3
  !else
    ${GetParent} "$0" $3
  !endif
  StrCmp $0 $3 path_done
  StrLen $2 $3
  IntCmp $2 2 0 +2 +2
    StrCpy $3 "$3\"
  StrCpy $5 "parent"
  StrCpy $0 $3
  Goto path_loop
path_fail:
  StrCpy $4 "unsafe"
path_done:
  Push $4
FunctionEnd
!macroend
!insertmacro PathChecks ""
!ifdef EXPORT_UNINSTALLER
!insertmacro PathChecks "un."
!endif

Function CheckFreshApp
  StrCmp $INSTDIR "${APPDIR}" +3
    MessageBox MB_ICONSTOP "Unsupported installation directory."
    Abort
  Push "${APPDIR}"
  Call CheckAncestors
  Pop $4
  StrCmp $4 "ok" +3
    MessageBox MB_ICONSTOP "Unsafe linked installation path."
    Abort
  Push "${SHORTCUT}"
  Call CheckAncestors
  Pop $4
  StrCmp $4 "ok" +3
    MessageBox MB_ICONSTOP "Unsafe linked shortcut path."
    Abort
  StrCpy $0 "${APPDIR}"
  System::Call 'kernel32::GetFileAttributesW(w r0) i .r1 ?e'
  Pop $2
  IntCmp $1 -1 +3
    MessageBox MB_ICONSTOP "An existing installation directory, even empty, is refused."
    Abort
  IntCmp $2 2 +4
  IntCmp $2 3 +3
    MessageBox MB_ICONSTOP "Unable to verify that the installation path is absent."
    Abort
  StrCpy $0 "${SHORTCUT}"
  System::Call 'kernel32::GetFileAttributesW(w r0) i .r1 ?e'
  Pop $2
  IntCmp $1 -1 +3
    MessageBox MB_ICONSTOP "An existing shortcut is refused."
    Abort
  IntCmp $2 2 +4
  IntCmp $2 3 +3
    MessageBox MB_ICONSTOP "Unable to verify that the shortcut path is absent."
    Abort
  ReadRegStr $0 HKCU "${APPKEY}" "InstallLocation"
  StrCmp $0 "" +3
    MessageBox MB_ICONSTOP "An existing registration remains. Uninstall the registered application first."
    Abort
FunctionEnd

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "This preview requires a 64-bit Windows system."
    Abort
  ${EndIf}
  SetShellVarContext current
  SetRegView 64
  Call CheckFreshApp
FunctionEnd

Section "Space Browser (required)"
  SetShellVarContext current
  SetRegView 64
  Call CheckFreshApp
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

Function un.CheckOwnedApp
  SetShellVarContext current
  SetRegView 64
  StrCmp $INSTDIR "${APPDIR}" +3
    MessageBox MB_ICONSTOP "Unexpected installation directory."
    Abort
  ReadRegStr $0 HKCU "${APPKEY}" "InstallLocation"
  StrCmp $0 "${APPDIR}" +3
    MessageBox MB_ICONSTOP "Application registration mismatch."
    Abort
  ReadRegStr $0 HKCU "${APPKEY}" "DisplayName"
  StrCmp $0 "Space Browser Developer Preview" +3
    MessageBox MB_ICONSTOP "Application identity mismatch."
    Abort
  ReadRegStr $0 HKCU "${APPKEY}" "Publisher"
  StrCmp $0 "SpaceCorps" +3
    MessageBox MB_ICONSTOP "Application publisher registration mismatch."
    Abort
  ReadRegStr $0 HKCU "${APPKEY}" "DisplayVersion"
  StrCmp $0 "${VERSION}" +3
    MessageBox MB_ICONSTOP "Application version registration mismatch."
    Abort
  Push "${APPDIR}"
  Call un.CheckAncestors
  Pop $4
  StrCmp $4 "ok" +3
    MessageBox MB_ICONSTOP "Unsafe linked installation path."
    Abort
  StrCpy $0 "${APPDIR}"
  System::Call 'kernel32::GetFileAttributesW(w r0) i .r1'
  IntCmp $1 -1 0 +3 +3
    MessageBox MB_ICONSTOP "Application directory missing."
    Abort
  IntOp $2 $1 & 0x10
  IntCmp $2 0 0 +3 +3
    MessageBox MB_ICONSTOP "Application path is not a directory."
    Abort
  !macro CheckOwnedFile PATH
    Push "${PATH}"
    Call un.CheckAncestors
    Pop $4
    StrCmp $4 "ok" +3
      MessageBox MB_ICONSTOP "Unsafe linked owned file or parent."
      Abort
    StrCpy $0 "${PATH}"
    System::Call 'kernel32::GetFileAttributesW(w r0) i .r1'
    IntCmp $1 -1 +5
    IntOp $2 $1 & 0x410
    IntCmp $2 0 +3
      MessageBox MB_ICONSTOP "Owned file path is a directory."
      Abort
  !macroend
  !insertmacro CheckOwnedFile "$INSTDIR\space-browser.exe"
  !insertmacro CheckOwnedFile "$INSTDIR\README.md"
  !insertmacro CheckOwnedFile "$INSTDIR\THIRD_PARTY_NOTICES.md"
  !insertmacro CheckOwnedFile "$INSTDIR\WHATWG-NOTICE.md"
  !insertmacro CheckOwnedFile "$INSTDIR\WHATWG-BSD-3-Clause.txt"
  !insertmacro CheckOwnedFile "$INSTDIR\RUST_STDLIB_COPYRIGHT.html"
  !insertmacro CheckOwnedFile "$INSTDIR\BUILDINFO.json"
  !insertmacro CheckOwnedFile "$INSTDIR\SIGNING.json"
  !insertmacro CheckOwnedFile "$INSTDIR\NSIS-COPYING.txt"
  !insertmacro CheckOwnedFile "$INSTDIR\uninstall.exe"
  !insertmacro CheckOwnedFile "${SHORTCUT}"
FunctionEnd

Function un.onInit
  Call un.CheckOwnedApp
FunctionEnd

Section "Uninstall"
  SetShellVarContext current
  SetRegView 64
  Call un.CheckOwnedApp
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
