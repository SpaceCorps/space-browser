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
!include "WordFunc.nsh"
Var Upgrade
Var OldVersion
Var StageDir
Var BackupDir
Var UpdaterPid
Var RunLock
!define APPKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\SpaceCorps.SpaceBrowser"
!define APPDIR "$LOCALAPPDATA\Programs\Space Browser"
!define SHORTCUT "$SMPROGRAMS\Space Browser.lnk"
!define STAGEDIR "$LOCALAPPDATA\Programs\Space Browser.next"
!define BACKUPDIR "$LOCALAPPDATA\Programs\Space Browser.previous"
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

# Verify fixed install ownership and paths, never replace an unknown directory.
Function CheckFreshApp
  StrCmp $INSTDIR "${APPDIR}" +3
    MessageBox MB_ICONSTOP "Unsupported installation directory." /SD IDOK
    Abort
  !macro SafePath PATH
    Push "${PATH}"
    Call CheckAncestors
    Pop $4
    StrCmp $4 "ok" +3
      MessageBox MB_ICONSTOP "Unsafe linked application path." /SD IDOK
      Abort
  !macroend
  !insertmacro SafePath "${APPDIR}"
  !insertmacro SafePath "${SHORTCUT}"
  !insertmacro SafePath "${STAGEDIR}"
  !insertmacro SafePath "${BACKUPDIR}"
  StrCpy $StageDir "${STAGEDIR}"
  StrCpy $BackupDir "${BACKUPDIR}"
  !macro RequireAbsent PATH
    StrCpy $0 "${PATH}"
    System::Call 'kernel32::GetFileAttributesW(w r0) i .r1 ?e'
    Pop $2
    IntCmp $1 -1 +3
      MessageBox MB_ICONSTOP "An existing staging or backup path requires recovery. Nothing changed." /SD IDOK
      Abort
    IntCmp $2 2 +4
    IntCmp $2 3 +3
      MessageBox MB_ICONSTOP "Cannot verify staging path is absent." /SD IDOK
      Abort
  !macroend
  !insertmacro RequireAbsent "${STAGEDIR}"
  !insertmacro RequireAbsent "${BACKUPDIR}"
  StrCpy $Upgrade "0"
  StrCpy $0 "${APPDIR}"
  System::Call 'kernel32::GetFileAttributesW(w r0) i .r1 ?e'
  Pop $2
  IntCmp $1 -1 fresh owned owned
fresh:
  IntCmp $2 2 fresh_registry
  IntCmp $2 3 fresh_registry
  MessageBox MB_ICONSTOP "Unable to verify installation path." /SD IDOK
  Abort
fresh_registry:
  ReadRegStr $0 HKCU "${APPKEY}" "InstallLocation"
  StrCmp $0 "" +3
    MessageBox MB_ICONSTOP "Unrelated or stale application registration exists." /SD IDOK
    Abort
  !insertmacro RequireAbsent "${SHORTCUT}"
  Return
owned:
  ; Existing folder must be a regular directory, exact application registration,
  ; strictly older numeric version, and exact known files only.
  IntOp $2 $1 & 0x10
  IntCmp $2 0 0 +3 +3
    MessageBox MB_ICONSTOP "Existing app path is not a directory." /SD IDOK
    Abort
  ReadRegStr $0 HKCU "${APPKEY}" "InstallLocation"
  StrCmp $0 "${APPDIR}" +3
    MessageBox MB_ICONSTOP "Unowned application directory." /SD IDOK
    Abort
  ReadRegStr $0 HKCU "${APPKEY}" "DisplayName"
  StrCmp $0 "Space Browser Developer Preview" +3
    MessageBox MB_ICONSTOP "Unknown installed application identity." /SD IDOK
    Abort
  ReadRegStr $0 HKCU "${APPKEY}" "Publisher"
  StrCmp $0 "SpaceCorps" +3
    MessageBox MB_ICONSTOP "Unknown installed publisher." /SD IDOK
    Abort
  ReadRegStr $OldVersion HKCU "${APPKEY}" "DisplayVersion"
  StrCmp $OldVersion "" 0 +3
    MessageBox MB_ICONSTOP "Missing installed version." /SD IDOK
    Abort
  ${VersionCompare} "$OldVersion" "${VERSION}" $0
  StrCmp $0 "2" +3
    MessageBox MB_ICONSTOP "Same-version or downgrade installation refused." /SD IDOK
    Abort
  FindFirst $6 $7 "$INSTDIR\*.*"
  loop:
    StrCmp $7 "" done
    StrCmp $7 "." next
    StrCmp $7 ".." next
    StrCmp $7 "space-browser.exe" known
    StrCmp $7 "README.md" known
    StrCmp $7 "THIRD_PARTY_NOTICES.md" known
    StrCmp $7 "WHATWG-NOTICE.md" known
    StrCmp $7 "WHATWG-BSD-3-Clause.txt" known
    StrCmp $7 "RUST_STDLIB_COPYRIGHT.html" known
    StrCmp $7 "BUILDINFO.json" known
    StrCmp $7 "SIGNING.json" known
    StrCmp $7 "NSIS-COPYING.txt" known
    StrCmp $7 "uninstall.exe" known
    FindClose $6
    MessageBox MB_ICONSTOP "Unknown installation file. No application or user data was changed." /SD IDOK
    Abort
  known:
    !insertmacro SafePath "$INSTDIR\$7"
    StrCpy $0 "$INSTDIR\$7"
    System::Call 'kernel32::GetFileAttributesW(w r0) i .r1'
    IntOp $2 $1 & 0x410
    IntCmp $2 0 next
    FindClose $6
    MessageBox MB_ICONSTOP "Unsafe owned installation file." /SD IDOK
    Abort
  next:
    FindNext $6 $7
    Goto loop
  done:
    FindClose $6
    IfFileExists "$INSTDIR\space-browser.exe" +3
      MessageBox MB_ICONSTOP "Owned browser executable missing." /SD IDOK
      Abort
    IfFileExists "$INSTDIR\uninstall.exe" +3
      MessageBox MB_ICONSTOP "Owned uninstaller missing." /SD IDOK
      Abort
    StrCpy $Upgrade "1"
FunctionEnd

Function WaitForUpdater
  StrCpy $UpdaterPid ""
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/UPDATEPID=" $UpdaterPid
  IfErrors done
  ; Numeric PID only. Wait on a process handle; never terminate another process.
  IntOp $0 $UpdaterPid + 0
  IntCmp $0 0 bad bad +1
  IntFmt $1 "%u" $0
  StrCmp $1 $UpdaterPid +2
    Goto bad
  System::Call 'kernel32::OpenProcess(i 0x00101000,i 0,i r0) p .r1 ?e'
  Pop $2
  StrCmp $1 0 process_missing
  StrCpy $4 ${NSIS_MAX_STRLEN}
  System::Call 'kernel32::QueryFullProcessImageNameW(p r1,i 0,w .r3,*i r4) i .r2'
  IntCmp $2 0 wrong_pid
  StrCmp $3 "$INSTDIR\space-browser.exe" +2
    Goto wrong_pid
  System::Call 'kernel32::WaitForSingleObject(p r1,i 60000) i .r2'
  System::Call 'kernel32::CloseHandle(p r1)'
  IntCmp $2 0 done bad bad
wrong_pid:
  System::Call 'kernel32::CloseHandle(p r1)'
  Goto bad
process_missing:
  IntCmp $2 87 done bad bad
bad:
  MessageBox MB_ICONSTOP "Browser did not exit cleanly. The existing installation was not changed." /SD IDOK
  Abort
done:
FunctionEnd

Function AcquireRunLock
  ; Exclusive handle prevents replacement while any updater-enabled instance
  ; holds a shared read handle. Only our per-user update-state directory is used.
  StrCpy $0 "$LOCALAPPDATA\SpaceCorps\SpaceBrowser\updates"
  !insertmacro SafePath "$0"
  CreateDirectory "$LOCALAPPDATA\SpaceCorps\SpaceBrowser\updates"
  !insertmacro SafePath "$LOCALAPPDATA\SpaceCorps\SpaceBrowser\updates\running.lock"
  StrCpy $0 "$LOCALAPPDATA\SpaceCorps\SpaceBrowser\updates\running.lock"
  System::Call 'kernel32::CreateFileW(w r0,i 0x80000000,i 0,p 0,i 4,i 0x80,p 0) p .r1'
  StrCmp $1 "-1" locked
  StrCpy $RunLock $1
  Return
locked:
  MessageBox MB_ICONSTOP "Another Space Browser instance may still be running. No installation files changed." /SD IDOK
  SetErrorLevel 1
  Abort
FunctionEnd
Function ReleaseRunLock
  StrCmp $RunLock "" done
  System::Call 'kernel32::CloseHandle(p $RunLock)'
  StrCpy $RunLock ""
done:
FunctionEnd
Function .onGUIEnd
  Call ReleaseRunLock
FunctionEnd

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "This preview requires a 64-bit Windows system." /SD IDOK
    Abort
  ${EndIf}
  SetShellVarContext current
  SetRegView 64
  StrCpy $RunLock ""
  Call WaitForUpdater
  Call CheckFreshApp
  Call AcquireRunLock
FunctionEnd

!macro DeleteOwned PATH
  !insertmacro SafePath "${PATH}\space-browser.exe"
  Delete "${PATH}\space-browser.exe"
  !insertmacro SafePath "${PATH}\README.md"
  Delete "${PATH}\README.md"
  !insertmacro SafePath "${PATH}\THIRD_PARTY_NOTICES.md"
  Delete "${PATH}\THIRD_PARTY_NOTICES.md"
  !insertmacro SafePath "${PATH}\WHATWG-NOTICE.md"
  Delete "${PATH}\WHATWG-NOTICE.md"
  !insertmacro SafePath "${PATH}\WHATWG-BSD-3-Clause.txt"
  Delete "${PATH}\WHATWG-BSD-3-Clause.txt"
  !insertmacro SafePath "${PATH}\RUST_STDLIB_COPYRIGHT.html"
  Delete "${PATH}\RUST_STDLIB_COPYRIGHT.html"
  !insertmacro SafePath "${PATH}\BUILDINFO.json"
  Delete "${PATH}\BUILDINFO.json"
  !insertmacro SafePath "${PATH}\SIGNING.json"
  Delete "${PATH}\SIGNING.json"
  !insertmacro SafePath "${PATH}\NSIS-COPYING.txt"
  Delete "${PATH}\NSIS-COPYING.txt"
  !insertmacro SafePath "${PATH}\uninstall.exe"
  Delete "${PATH}\uninstall.exe"
  RMDir "${PATH}"
!macroend
!macro RegisterVersion VERSION_VALUE
  WriteRegStr HKCU "${APPKEY}" "DisplayName" "Space Browser Developer Preview"
  WriteRegStr HKCU "${APPKEY}" "Publisher" "SpaceCorps"
  WriteRegStr HKCU "${APPKEY}" "DisplayVersion" "${VERSION_VALUE}"
  WriteRegStr HKCU "${APPKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${APPKEY}" "DisplayIcon" "$INSTDIR\space-browser.exe"
  WriteRegStr HKCU "${APPKEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "${APPKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${APPKEY}" "NoRepair" 1
!macroend

Section "Space Browser (required)"
  SetShellVarContext current
  SetRegView 64
  Call CheckFreshApp
  ClearErrors
  SetOutPath "$StageDir"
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
  WriteUninstaller "$StageDir\uninstall.exe"
!else
  File "uninstall.exe"
!endif
  IfErrors failed_stage
  ; Candidate health is a native no-network/renderer initialization entrypoint.
  nsExec::ExecToStack /TIMEOUT=15000 '"$StageDir\space-browser.exe" --update-health'
  Pop $0
  Pop $1
  IfErrors failed_stage
  StrCmp $0 '0' +2
    Goto failed_stage
  SetOutPath "$TEMP"
  ; Re-check all owned fixed paths directly before switching directories.
  !insertmacro SafePath "${APPDIR}"
  !insertmacro SafePath "${STAGEDIR}"
  !insertmacro SafePath "${BACKUPDIR}"
  !insertmacro SafePath "${SHORTCUT}"
  StrCmp $Upgrade "1" 0 swap_new
  ClearErrors
  Rename "$INSTDIR" "$BackupDir"
  IfErrors failed_stage
swap_new:
  ClearErrors
  Rename "$StageDir" "$INSTDIR"
  IfErrors rollback_missing
  nsExec::ExecToStack /TIMEOUT=15000 '"$INSTDIR\space-browser.exe" --update-health'
  Pop $0
  Pop $1
  IfErrors rollback_new
  StrCmp $0 '0' +2
    Goto rollback_new
  ClearErrors
  CreateShortCut "${SHORTCUT}" "$INSTDIR\space-browser.exe"
  !insertmacro RegisterVersion "${VERSION}"
  IfErrors rollback_new
  StrCmp $Upgrade "1" 0 success
  !insertmacro SafePath "${BACKUPDIR}"
  ClearErrors
  !insertmacro DeleteOwned "$BackupDir"
  IfErrors failed_cleanup
  StrCpy $0 "$BackupDir"
  System::Call 'kernel32::GetFileAttributesW(w r0) i .r1'
  IntCmp $1 -1 success failed_cleanup failed_cleanup
success:
  Call ReleaseRunLock
  ; A pending update accepted at clean browser exit restarts the newly installed app.
  StrCmp $UpdaterPid "" +2
    Exec '"$INSTDIR\space-browser.exe"'
  Goto done
rollback_new:
  SetOutPath "$TEMP"
  Rename "$INSTDIR" "$StageDir"
  IfErrors failed_recovery
rollback_missing:
  StrCmp $Upgrade "1" 0 rollback_fresh
  ClearErrors
  Rename "$BackupDir" "$INSTDIR"
  IfErrors failed_recovery
  ClearErrors
  !insertmacro RegisterVersion "$OldVersion"
  CreateShortCut "${SHORTCUT}" "$INSTDIR\space-browser.exe"
  IfErrors failed_recovery
  Goto failed_stage
rollback_fresh:
  Delete "${SHORTCUT}"
  DeleteRegKey HKCU "${APPKEY}"
failed_stage:
  SetOutPath "$TEMP"
  !insertmacro SafePath "${STAGEDIR}"
  !insertmacro DeleteOwned "$StageDir"
  MessageBox MB_ICONSTOP "Installation failed; previous version was preserved or restored." /SD IDOK
  SetErrorLevel 1
  Abort
failed_cleanup:
  MessageBox MB_ICONSTOP "Updated app installed but previous owned backup could not be removed. Recovery data preserved." /SD IDOK
  SetErrorLevel 2
  Abort
failed_recovery:
  ; Preserve both known directories for manual recovery; never recursively delete.
  MessageBox MB_ICONSTOP "Update recovery required. Existing backup and staged files were preserved." /SD IDOK
  SetErrorLevel 2
  Abort
done:
SectionEnd

!ifdef EXPORT_UNINSTALLER
; Export only, never execute the generated outer artifact. The final compiler
; pass imports the independently signed and trusted exact uninstaller.
!uninstfinalize 'cmd /D /C copy /Y "%1" "uninstall.exe" >nul' = 0

Function un.CheckOwnedApp
  SetShellVarContext current
  SetRegView 64
  StrCmp $INSTDIR "${APPDIR}" +3
    MessageBox MB_ICONSTOP "Unexpected installation directory." /SD IDOK
    Abort
  ReadRegStr $0 HKCU "${APPKEY}" "InstallLocation"
  StrCmp $0 "${APPDIR}" +3
    MessageBox MB_ICONSTOP "Application registration mismatch." /SD IDOK
    Abort
  ReadRegStr $0 HKCU "${APPKEY}" "DisplayName"
  StrCmp $0 "Space Browser Developer Preview" +3
    MessageBox MB_ICONSTOP "Application identity mismatch." /SD IDOK
    Abort
  ReadRegStr $0 HKCU "${APPKEY}" "Publisher"
  StrCmp $0 "SpaceCorps" +3
    MessageBox MB_ICONSTOP "Application publisher registration mismatch." /SD IDOK
    Abort
  ReadRegStr $0 HKCU "${APPKEY}" "DisplayVersion"
  StrCmp $0 "${VERSION}" +3
    MessageBox MB_ICONSTOP "Application version registration mismatch." /SD IDOK
    Abort
  Push "${APPDIR}"
  Call un.CheckAncestors
  Pop $4
  StrCmp $4 "ok" +3
    MessageBox MB_ICONSTOP "Unsafe linked installation path." /SD IDOK
    Abort
  StrCpy $0 "${APPDIR}"
  System::Call 'kernel32::GetFileAttributesW(w r0) i .r1'
  IntCmp $1 -1 0 +3 +3
    MessageBox MB_ICONSTOP "Application directory missing." /SD IDOK
    Abort
  IntOp $2 $1 & 0x10
  IntCmp $2 0 0 +3 +3
    MessageBox MB_ICONSTOP "Application path is not a directory." /SD IDOK
    Abort
  !macro CheckOwnedFile PATH
    Push "${PATH}"
    Call un.CheckAncestors
    Pop $4
    StrCmp $4 "ok" +3
      MessageBox MB_ICONSTOP "Unsafe linked owned file or parent." /SD IDOK
      Abort
    StrCpy $0 "${PATH}"
    System::Call 'kernel32::GetFileAttributesW(w r0) i .r1'
    IntCmp $1 -1 +5
    IntOp $2 $1 & 0x410
    IntCmp $2 0 +3
      MessageBox MB_ICONSTOP "Owned file path is a directory." /SD IDOK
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
