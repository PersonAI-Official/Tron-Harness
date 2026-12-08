!define TRON_RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"
!define TRON_STARTUP_KEY "Software\Tron\Desktop"
!define TRON_STARTUP_NAME "com.tron.desktop"

# Tron keeps all user data next to the executable (see resolveDesktopDataDir).
# Installing for all users would put that data under Program Files, which a
# standard user cannot write, so an interactive install is always per-user.
# A previous all-users installation must be removed first; otherwise a second
# per-user copy would be installed alongside it.
!macro customInstallMode
  !ifndef BUILD_UNINSTALLER
    ${If} $hasPerMachineInstallation == "1"
      ${IfNot} ${Silent}
        MessageBox MB_OK|MB_ICONSTOP "检测到 Tron 曾为所有用户安装。$\r$\nTron was previously installed for all users.$\r$\n$\r$\n请先在“应用和功能”中卸载旧版本，再运行此安装包。$\r$\nUninstall the old version first, then run this installer again."
      ${EndIf}
      SetErrorLevel 2
      Quit
    ${EndIf}
    StrCpy $isForceCurrentInstall "1"
  !endif
!macroend

# User data lives in the installation directory, so a directory this account
# cannot write (for example C:\Program Files) is not a valid install target.
# The page itself is skipped; only a rejected directory shows a message and
# falls back to the current user's default install directory.
!macro customPageAfterChangeDir
  Page custom tronValidateInstallDir
!macroend

!ifndef BUILD_UNINSTALLER
Function tronValidateInstallDir
  Call tronIsProgramFiles
  StrCmp $0 "1" tronDirRejected 0
  Call tronInstallDirWritable
  StrCmp $0 "1" 0 tronDirRejected
  Abort

  tronDirRejected:
  MessageBox MB_OK|MB_ICONEXCLAMATION "Tron 不能安装到 Program Files，或安装到当前用户没有写入权限的目录：$INSTDIR$\r$\nTron refuses to install into Program Files or a folder this user cannot write to.$\r$\n$\r$\n已改用当前用户的默认安装目录，请继续安装。$\r$\nUsing the current user's default installation folder instead."
  StrCpy $INSTDIR "$LOCALAPPDATA\Programs\${APP_FILENAME}"
  Abort
FunctionEnd

Function tronIsProgramFiles
  Push $1
  Push $2
  StrCpy $0 "0"
  StrLen $1 "$PROGRAMFILES64\"
  StrCpy $2 "$INSTDIR" $1
  StrCmp $2 "$PROGRAMFILES64\" tronProgramFilesYes
  StrLen $1 "$PROGRAMFILES\"
  StrCpy $2 "$INSTDIR" $1
  StrCmp $2 "$PROGRAMFILES\" tronProgramFilesYes
  Goto tronProgramFilesDone

  tronProgramFilesYes:
  StrCpy $0 "1"

  tronProgramFilesDone:
  Pop $2
  Pop $1
FunctionEnd

Function tronInstallDirWritable
  StrCpy $0 "0"
  Push $1
  ClearErrors
  CreateDirectory "$INSTDIR"
  IfErrors tronInstallDirWritableDone
  ClearErrors
  FileOpen $1 "$INSTDIR\.tron-install-write-test" w
  IfErrors tronInstallDirWritableDone
  FileClose $1
  Delete "$INSTDIR\.tron-install-write-test"
  StrCpy $0 "1"

  tronInstallDirWritableDone:
  Pop $1
FunctionEnd
!endif

!macro customInstall
  # Initialize once, including when upgrading from a version without startup
  # support. Subsequent upgrades preserve a user's disabled startup setting.
  ReadRegDWORD $0 HKCU "${TRON_STARTUP_KEY}" "StartupInitialized"
  ${If} $0 != 1
    WriteRegStr HKCU "${TRON_RUN_KEY}" "${TRON_STARTUP_NAME}" '$\"$appExe$\" --tron-startup'
    WriteRegDWORD HKCU "${TRON_STARTUP_KEY}" "StartupInitialized" 1
  ${Else}
    # Refresh the executable path if the user changed the installation directory.
    ReadRegStr $0 HKCU "${TRON_RUN_KEY}" "${TRON_STARTUP_NAME}"
    ${If} $0 != ""
      WriteRegStr HKCU "${TRON_RUN_KEY}" "${TRON_STARTUP_NAME}" '$\"$appExe$\" --tron-startup'
    ${EndIf}
  ${EndIf}
!macroend

# Keep install-local user data during upgrades and by default on uninstall.
# The default electron-builder uninstaller removes the entire installation.
!macro customRemoveFiles
  SetOutPath "$TEMP"
  FindFirst $0 $1 "$INSTDIR\*"
  tron_remove_next:
    StrCmp $1 "" tron_remove_done
    StrCmp $1 "." tron_remove_continue
    StrCmp $1 ".." tron_remove_continue
    StrCmp $1 "data" tron_remove_continue
    IfFileExists "$INSTDIR\$1\*.*" 0 tron_remove_file
    RMDir /r "$INSTDIR\$1"
    Goto tron_remove_continue
  tron_remove_file:
    Delete "$INSTDIR\$1"
  tron_remove_continue:
    FindNext $0 $1
    Goto tron_remove_next
  tron_remove_done:
    FindClose $0
    RMDir "$INSTDIR"
!macroend

!macro customUnInstall
  # electron-builder invokes the old uninstaller with --updated during upgrades.
  ${IfNot} ${isUpdated}
    DeleteRegValue HKCU "${TRON_RUN_KEY}" "${TRON_STARTUP_NAME}"
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run" "${TRON_STARTUP_NAME}"
    DeleteRegKey HKCU "${TRON_STARTUP_KEY}"
  ${EndIf}
!macroend

# electron-builder adds an optional checkbox to the assisted uninstaller and
# runs this section after customRemoveFiles has preserved the data directory.
!macro customUnInstallSection
  Section /o "un.Delete personal data (data) / 删除个人数据"
    # The installed uninstaller also runs silently during an upgrade.
    ${IfNot} ${isUpdated}
      # Use extended-length Win32 paths: extracted skill templates can exceed
      # MAX_PATH even when the installation directory itself is short.
      StrCpy $0 "$INSTDIR" 2
      ${If} $0 == "\\"
        StrCpy $0 "$INSTDIR" "" 2
        StrCpy $0 "\\?\UNC\$0\data"
      ${Else}
        StrCpy $0 "\\?\$INSTDIR\data"
      ${EndIf}
      StrCpy $1 0
      tron_delete_data_retry:
        ClearErrors
        RMDir /r "$0"
        IfErrors tron_delete_data_wait
        IfFileExists "$0" tron_delete_data_wait tron_delete_data_done
      tron_delete_data_wait:
        IntOp $1 $1 + 1
        ${If} $1 < 10
          Sleep 500
          Goto tron_delete_data_retry
        ${EndIf}
        SetErrorLevel 1
        Abort "Unable to delete personal data / 无法删除个人数据: $INSTDIR\data"
      tron_delete_data_done:
      RMDir "$INSTDIR"
    ${EndIf}
  SectionEnd
!macroend
