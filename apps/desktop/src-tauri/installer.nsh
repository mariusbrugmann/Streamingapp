; Gives stremio:// links back to the app that had them, unless a newer version is about to
; follow. The program does it, because it knows what was there before.
!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode <> 1
    ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --give-links-back'
  ${EndIf}
!macroend
