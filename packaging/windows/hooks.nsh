; Hooks of the Windows installer (bundle.windows.nsis.installerHooks in tauri-nsis.conf.json).
;
; The uninstaller of the Tauri template removes the "Start at login" value named after the product
; ("Inference Brain"). The app writes its own value, "InferenceBrain" (src/platform/windows/registry.rs),
; so the removal is repeated here for that name. An update keeps the value, like the template does.
;
; The template's uninstall page has one box, "Delete the application data", that removes only the
; window's web data. Here that box gets a plain label and also removes the three folders the app
; keeps its data in: models, engines, logs and downloads in %LOCALAPPDATA%\InferenceBrain, settings
; and the app's catalog in %LOCALAPPDATA%\inference-brain, the user catalog in
; %APPDATA%\inference-brain, and the control socket's folder in %ProgramData% (through
; `ib uninstall-data`, below). A note under the box says what stays when
; it is not ticked. Nothing else is deleted: not a model file added from another folder, not the
; gateway key in the Windows Credential Manager. Off by default; a silent or update run never ticks it.
;
; An install finds that data again, so it says so: when the settings folder of an earlier install
; holds app.toml or the app's catalog and the program is not installed any more, one information box
; (below) says that they will be used and how to start fresh. It never shows on an update, a silent or
; passive run, or an install over the program still there, and it deletes nothing.
;
; The template closes only the window before it copies files, and a silent run skips a file it cannot
; write without an error: ib.exe, the daemon that keeps running behind the window, then stayed at the
; old version while the setup reported success. So the install and the uninstall both stop it first
; (ibStopProgram, below) and give up with an error when it cannot be replaced.
;
; Strings are per language: 1033 English, 1031 German (bundle.windows.nsis.languages). This file is
; included before the language files, so the numeric ids stand where LANG_* are not defined yet.
; The install-mode page's misspelled `choowHowToInstall` needs no string here: the template sets it
; empty after each language and falls back to `chooseHowToInstall` of its own language files.

LangString ibDeleteData 1033 "Also delete models, engines and settings"
LangString ibDeleteData 1031 "Auch Modelle, Engines und Einstellungen löschen"
LangString ibDataStays 1033 "Your models, engines and logs stay in %LOCALAPPDATA%\InferenceBrain, your settings in %LOCALAPPDATA%\inference-brain and %APPDATA%\inference-brain, and the gateway key in the Windows Credential Manager. Tick the box to delete these folders too; model files you added from other folders stay where they are."
LangString ibDataStays 1031 "Ihre Modelle, Engines und Logs bleiben in %LOCALAPPDATA%\InferenceBrain, Ihre Einstellungen in %LOCALAPPDATA%\inference-brain und %APPDATA%\inference-brain und der Gateway-Schlüssel in der Windows-Anmeldeinformationsverwaltung. Mit dem Häkchen werden diese Ordner mitgelöscht; Modelldateien, die Sie aus anderen Ordnern hinzugefügt haben, bleiben, wo sie sind."
LangString ibEarlierSetup 1033 "An earlier setup of Inference Brain was found. Its settings, models and engines (in %LOCALAPPDATA%\inference-brain and %LOCALAPPDATA%\InferenceBrain) will be used again.$\r$\n$\r$\nTo start fresh, uninstall Inference Brain with $\"Also delete models, engines and settings$\" ticked, or run $\"ib.exe uninstall-data$\" in the install folder. The command lists the folders and deletes them only with --yes."
LangString ibEarlierSetup 1031 "Eine frühere Einrichtung von Inference Brain wurde gefunden. Die Einstellungen, Modelle und Engines (in %LOCALAPPDATA%\inference-brain und %LOCALAPPDATA%\InferenceBrain) werden weiterverwendet.$\r$\n$\r$\nFür einen Neuanfang Inference Brain deinstallieren, mit Häkchen bei „Auch Modelle, Engines und Einstellungen löschen“, oder „ib.exe uninstall-data“ im Installationsordner ausführen. Der Befehl listet die Ordner auf und löscht sie nur mit --yes."

LangString ibInUse 1033 "ib.exe is still in use and could not be replaced. Close every program that uses Inference Brain, then run the setup again."
LangString ibInUse 1031 "ib.exe wird noch verwendet und konnte nicht ersetzt werden. Schließen Sie alle Programme, die Inference Brain verwenden, und starten Sie das Setup erneut."

; Closes the window, then the daemon: `ib shutdown` first, so that it stops its engines itself, then
; the template's own Restart Manager step for an ib.exe that is still there. The window goes first
; because it would start the daemon again. The last check opens the file for writing, unchanged: it
; fails as long as a process runs it.
!macro ibStopProgram
  !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
  ${If} ${FileExists} "$INSTDIR\ib.exe"
    nsExec::Exec /TIMEOUT=130000 '"$INSTDIR\ib.exe" shutdown'
    Pop $0 ; no daemon is an error here too: the steps below decide
    !insertmacro CheckIfAppIsRunning "$INSTDIR\ib.exe" "${PRODUCTNAME}"
    ${For} $1 1 20
      ClearErrors
      FileOpen $0 "$INSTDIR\ib.exe" a
      ${IfNot} ${Errors}
        FileClose $0
        ${ExitFor}
      ${EndIf}
      Sleep 500
    ${Next}
    ${If} ${Errors}
      SetErrorLevel 2
      Abort "$(ibInUse)"
    ${EndIf}
  ${EndIf}
!macroend

; The template defines its own show function for the uninstall confirm page (un.ConfirmShow, which
; adds the box) right before it inserts MUI_UNPAGE_CONFIRM. This replacement of that page macro
; puts a wrapper in its place: the template's function runs first, then the box gets our label and
; the note goes under it. The rest is the body of MUI2's own MUI_UNPAGE_CONFIRM.
!macroundef MUI_UNPAGE_CONFIRM
!macro MUI_UNPAGE_CONFIRM
  !ifdef MUI_PAGE_CUSTOMFUNCTION_SHOW
    !undef MUI_PAGE_CUSTOMFUNCTION_SHOW
  !endif
  !define MUI_PAGE_CUSTOMFUNCTION_SHOW un.ibConfirmShow
  Function un.ibConfirmShow
    Call un.ConfirmShow
    SendMessage $DeleteAppDataCheckbox ${WM_SETTEXT} 0 "STR:$(ibDeleteData)"
    ; $1 inner dialog, $2 its DPI; the note sits under the box (y 100, height 25 at 96 DPI).
    FindWindow $1 "#32770" "" $HWNDPARENT
    System::Call "user32::GetDpiForWindow(p r1) i .r2"
    IntOp $4 0 * $2
    IntOp $5 132 * $2
    IntOp $6 440 * $2
    IntOp $7 90 * $2
    IntOp $4 $4 / 96
    IntOp $5 $5 / 96
    IntOp $6 $6 / 96
    IntOp $7 $7 / 96
    System::Call 'user32::CreateWindowEx(i ${__NSD_Label_EXSTYLE}, w "${__NSD_Label_CLASS}", w "", i ${__NSD_Label_STYLE}, i r4, i r5, i r6, i r7, p r1, i0, i0, i0) i .s'
    Pop $3
    ; The text goes in by message: System::Call would split it at its commas.
    SendMessage $3 ${WM_SETTEXT} 0 "STR:$(ibDataStays)"
    SendMessage $HWNDPARENT ${WM_GETFONT} 0 0 $1
    SendMessage $3 ${WM_SETFONT} $1 1
  FunctionEnd
  !insertmacro MUI_UNPAGE_INIT
  !insertmacro MUI_PAGEDECLARATION_CONFIRM
!macroend

; Ticked, the product deletes its own folders first, while ib.exe is still there: `ib uninstall-data
; --yes` reaches paths beyond 260 characters, where RMDir /r leaves files (an engine's Python
; packages), and the control socket's folder %ProgramData%\IB-<hex>, named from the user's
; SID. The app and its daemon are closed first, ticked or not. The RMDir /r
; of POSTUNINSTALL stay as the fallback when ib.exe fails or is missing.
!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro ibStopProgram
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    nsExec::Exec '"$INSTDIR\ib.exe" uninstall-data --yes'
    Pop $0 ; the exit code: a failure leaves the fallback below to do what it can
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "InferenceBrain"
  ${EndIf}
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    SetShellVarContext current
    RMDir /r "$LOCALAPPDATA\InferenceBrain"
    RMDir /r "$LOCALAPPDATA\inference-brain"
    RMDir /r "$APPDATA\inference-brain"
  ${EndIf}
!macroend

; The install-time notice: app.toml and inference-brain.models.toml are what the app writes in its
; settings folder (the second is the catalog its setup made). Only a box with OK, and only where
; someone can read it: not on an update, not silent or passive, not over the program still there.
!macro NSIS_HOOK_PREINSTALL
  ${IfNot} ${Silent}
  ${AndIf} $PassiveMode <> 1
  ${AndIf} $UpdateMode <> 1
  ${AndIfNot} ${FileExists} "$INSTDIR\${MAINBINARYNAME}.exe"
    ${If} ${FileExists} "$LOCALAPPDATA\inference-brain\app.toml"
    ${OrIf} ${FileExists} "$LOCALAPPDATA\inference-brain\inference-brain.models.toml"
      MessageBox MB_OK|MB_ICONINFORMATION "$(ibEarlierSetup)"
    ${EndIf}
  ${EndIf}
  !insertmacro ibStopProgram
!macroend
