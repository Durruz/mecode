!macro NSIS_HOOK_POSTINSTALL
  WriteRegStr HKCU "Software\Classes\${BUNDLEID}" "" "URL:Mecode chat"
  WriteRegStr HKCU "Software\Classes\${BUNDLEID}" "URL Protocol" ""
  WriteRegStr HKCU "Software\Classes\${BUNDLEID}" "InstallPath" "$INSTDIR\${MAINBINARYNAME}.exe"
  WriteRegStr HKCU "Software\Classes\${BUNDLEID}\shell\open\command" "" '$\"$INSTDIR\${MAINBINARYNAME}.exe$\" $\"%1$\"'
  WriteRegStr HKCU "Software\Classes\AppUserModelId\${BUNDLEID}" "DisplayName" "${PRODUCTNAME}"
  WriteRegStr HKCU "Software\Classes\AppUserModelId\${BUNDLEID}" "IconUri" "$INSTDIR\${MAINBINARYNAME}.exe"
  ; Notifications use protocol activation, so Windows only needs a persistence marker.
  WriteRegStr HKCU "Software\Classes\AppUserModelId\${BUNDLEID}" "CustomActivator" "{C44DE12E-FDDC-4365-8F00-D3A79428C1BC}"
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ReadRegStr $0 HKCU "Software\Classes\${BUNDLEID}" "InstallPath"
  StrCmp $0 "$INSTDIR\${MAINBINARYNAME}.exe" 0 +3
    DeleteRegKey HKCU "Software\Classes\AppUserModelId\${BUNDLEID}"
    DeleteRegKey HKCU "Software\Classes\${BUNDLEID}"
!macroend
