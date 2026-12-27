; FluxGate kurulum programı. scripts/paketle.ps1 derler:
;   makensis /DVERSION=0.1.0 /DSTAGE=<dosyaların klasörü> /DOUT=<çıktı.exe> fluxgate.nsi
; Servisi kuran, durduran ve kaldıran kod burada değil, mydpi-service.exe içindedir.
Unicode true
ManifestDPIAware true
SetCompressor /SOLID lzma
RequestExecutionLevel admin

!include MUI2.nsh
!include LogicLib.nsh
!include x64.nsh
!include WinVer.nsh
!include FileFunc.nsh

!define NAME "FluxGate"
!define ARP "Software\Microsoft\Windows\CurrentVersion\Uninstall\MyDpi"
!define RUN "Software\Microsoft\Windows\CurrentVersion\Run"
!define DATA "app.mydpi.desktop"
!define WEBVIEW "Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"

Name "${NAME}"
OutFile "${OUT}"
; Klasör seçtirilmez: servis yönetici yetkisiyle çalışır, dosyaları normal
; kullanıcının değiştirebileceği bir yerde durmamalı.
InstallDir "$PROGRAMFILES64\MyDpi"
BrandingText "${NAME} ${VERSION}"
VIProductVersion "${VERSION}.0"
VIAddVersionKey /LANG=0 "ProductName" "${NAME}"
VIAddVersionKey /LANG=0 "FileDescription" "${NAME}"
VIAddVersionKey /LANG=0 "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=0 "LegalCopyright" "GPL-3.0"

!define MUI_ICON "..\app\icons\icon.ico"
!define MUI_UNICON "..\app\icons\icon.ico"
!define MUI_ABORTWARNING
!define MUI_WELCOMEPAGE_TEXT "$(WELCOME)"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
; Kurulum yöneticidir, arayüz olmamalı: açık olan Gezgin üzerinden normal yetkiyle açılır.
!define MUI_FINISHPAGE_RUN "$WINDIR\explorer.exe"
!define MUI_FINISHPAGE_RUN_PARAMETERS "$\"$INSTDIR\mydpi-app.exe$\""
!define MUI_FINISHPAGE_RUN_TEXT "$(OPEN)"
!define MUI_FINISHPAGE_TEXT "$(FINISH)"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Turkish"
!insertmacro MUI_LANGUAGE "English"

LangString WELCOME ${LANG_TURKISH} "Bağlantıların ilk paketini bölerek gönderen ve yanlış DNS yanıtlarını düzelten bir ağ aracı kurar.$\r$\n$\r$\nKurulumdan sonra pencerede bir kez Aç'a basman yeterli. Pencereyi kapatsan da arkada çalışır, bilgisayar yeniden açılınca kendiliğinden başlar."
LangString WELCOME ${LANG_ENGLISH} "Installs a network tool that sends the first packet of connections in pieces and corrects wrong DNS answers.$\r$\n$\r$\nAfter setup, press Turn on once. It keeps working in the background when you close the window, and starts by itself when your PC starts."
LangString FINISH ${LANG_TURKISH} "${NAME} kuruldu. Henüz kapalı: pencerede Aç'a basınca çalışmaya başlar."
LangString FINISH ${LANG_ENGLISH} "${NAME} is installed. It is still off: press Turn on in the window to start it."
LangString OPEN ${LANG_TURKISH} "${NAME} penceresini aç"
LangString OPEN ${LANG_ENGLISH} "Open ${NAME}"
LangString OLD_WINDOWS ${LANG_TURKISH} "${NAME}, 64 bit Windows 10 (2004) ya da daha yenisini ister."
LangString OLD_WINDOWS ${LANG_ENGLISH} "${NAME} needs 64-bit Windows 10 (2004) or later."
LangString NO_WEBVIEW ${LANG_TURKISH} "Pencere için Microsoft Edge WebView2 gerekiyor ve bu bilgisayarda yok. Microsoft'un sitesinden kurup yeniden dene:$\r$\nhttps://developer.microsoft.com/microsoft-edge/webview2/"
LangString NO_WEBVIEW ${LANG_ENGLISH} "The window needs Microsoft Edge WebView2, which is missing on this PC. Install it from Microsoft and try again:$\r$\nhttps://developer.microsoft.com/microsoft-edge/webview2/"
LangString NOT_STOPPED ${LANG_TURKISH} "Çalışan ${NAME} durdurulamadı. Bilgisayarı yeniden başlatıp yeniden dene."
LangString NOT_STOPPED ${LANG_ENGLISH} "The running ${NAME} could not be stopped. Restart your PC and try again."
LangString NOT_INSTALLED ${LANG_TURKISH} "Servis kurulamadı. ${NAME} çalışmayacak; Ayarlar > Uygulamalar'dan kaldırabilirsin."
LangString NOT_INSTALLED ${LANG_ENGLISH} "The service could not be installed. ${NAME} will not work; you can remove it from Settings > Apps."
LangString NOT_REMOVED ${LANG_TURKISH} "${NAME} tam kaldırılamadı. Bilgisayarı yeniden başlatıp yeniden dene."
LangString NOT_REMOVED ${LANG_ENGLISH} "${NAME} could not be fully removed. Restart your PC and try again."

!include catisma.nsh

; Kurulu dosyalara güvenmeden, geçici klasördeki kopyayla çalışır: kurulu olanlar
; eksik olabilir ya da kendini silemez.
!macro SERVICE_TOOL COMMAND
  InitPluginsDir
  SetOutPath "$PLUGINSDIR"
  File "${STAGE}\mydpi-service.exe"
  File "${STAGE}\WinDivert.dll"
  File "${STAGE}\WinDivert64.sys"
  nsExec::ExecToLog '"$PLUGINSDIR\mydpi-service.exe" ${COMMAND}'
  Pop $0
!macroend

; Pencere açıkken kaldırılırsa tarayıcı bileşeni birkaç saniye daha yaşar ve
; klasörünü kilitler: en çok 15 sn yeniden denenir.
!macro REMOVE_DATA FOLDER
  ${ForEach} $1 1 30 + 1
    ${IfNot} ${FileExists} "${FOLDER}\*.*"
      ${ExitFor}
    ${EndIf}
    RMDir /r "${FOLDER}"
    Sleep 500
  ${Next}
!macroend

!macro STOP_WITH MESSAGE
  MessageBox MB_OK|MB_ICONSTOP "${MESSAGE}" /SD IDOK
  SetErrorLevel 1
  Quit
!macroend

Function .onInit
  SetRegView 64
  ${IfNot} ${IsNativeAMD64}
  ${OrIfNot} ${AtLeastBuild} 19041
    !insertmacro STOP_WITH "$(OLD_WINDOWS)"
  ${EndIf}
  ReadRegStr $0 HKLM "SOFTWARE\WOW6432Node\${WEBVIEW}" "pv"
  ${If} $0 == ""
    ReadRegStr $0 HKCU "Software\${WEBVIEW}" "pv"
  ${EndIf}
  ${If} $0 == ""
  ${OrIf} $0 == "0.0.0.0"
    !insertmacro STOP_WITH "$(NO_WEBVIEW)"
  ${EndIf}
  Call CheckConflicts
FunctionEnd

Function un.onInit
  SetRegView 64
FunctionEnd

Section
  SetShellVarContext all
  StrCpy $1 "yeni"
  ${If} ${FileExists} "$INSTDIR\mydpi-service.exe"
    StrCpy $1 "guncelleme"
  ${EndIf}
  !insertmacro SERVICE_TOOL stop
  ${If} $0 != 0
    !insertmacro STOP_WITH "$(NOT_STOPPED)"
  ${EndIf}
  ${If} $1 == "guncelleme"
    ; Windows, kapanan programın dosyasını kısa süre kilitli tutabilir.
    Sleep 1000
  ${EndIf}

  SetOutPath "$INSTDIR"
  WriteUninstaller "$INSTDIR\kaldir.exe"
  File "${STAGE}\mydpi-service.exe"
  File "${STAGE}\mydpi-app.exe"
  File "${STAGE}\WinDivert.dll"
  File "${STAGE}\WinDivert64.sys"
  File "${STAGE}\LICENSE.txt"
  File "${STAGE}\WinDivert-LICENSE.txt"
  File "${STAGE}\THIRD-PARTY-LICENSES.txt"
  ${IfNot} ${FileExists} "$INSTDIR\istenen"
    ; Motor ilk kez kullanıcı istemeden açılmaz.
    FileOpen $2 "$INSTDIR\istenen" w
    FileWrite $2 "kapali"
    FileClose $2
  ${EndIf}

  WriteRegStr HKLM "${ARP}" "DisplayName" "${NAME}"
  WriteRegStr HKLM "${ARP}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "${ARP}" "DisplayIcon" "$INSTDIR\mydpi-app.exe"
  WriteRegStr HKLM "${ARP}" "Publisher" "${NAME}"
  WriteRegStr HKLM "${ARP}" "UninstallString" '"$INSTDIR\kaldir.exe"'
  WriteRegStr HKLM "${ARP}" "QuietUninstallString" '"$INSTDIR\kaldir.exe" /S'
  WriteRegDWORD HKLM "${ARP}" "NoModify" 1
  WriteRegDWORD HKLM "${ARP}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $3 $4 $5
  WriteRegDWORD HKLM "${ARP}" "EstimatedSize" $3
  CreateShortcut "$SMPROGRAMS\${NAME}.lnk" "$INSTDIR\mydpi-app.exe"

  nsExec::ExecToLog '"$INSTDIR\mydpi-service.exe" install'
  Pop $0
  ${If} $0 != 0
    !insertmacro STOP_WITH "$(NOT_INSTALLED)"
  ${EndIf}
  ${If} $1 == "guncelleme"
    ; Güncellemeden önce açıksa yeniden açılsın; kapalıysa servis 20 sn sonra kendisi kapanır.
    nsExec::Exec '"$SYSDIR\sc.exe" start MyDpi'
    Pop $0
  ${EndIf}
SectionEnd

Section "Uninstall"
  !insertmacro SERVICE_TOOL uninstall
  ${If} $0 != 0
    !insertmacro STOP_WITH "$(NOT_REMOVED)"
  ${EndIf}
  SetOutPath "$TEMP"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\WinDivert-LICENSE.txt"
  Delete "$INSTDIR\THIRD-PARTY-LICENSES.txt"
  Delete "$INSTDIR\kaldir.exe"
  RMDir "$INSTDIR"
  SetShellVarContext all
  Delete "$SMPROGRAMS\${NAME}.lnk"
  DeleteRegKey HKLM "${ARP}"
  ; Görünüm tercihleri ve pencerenin tarayıcı verisi, kaldıran kullanıcınınki.
  SetShellVarContext current
  DeleteRegValue HKCU "${RUN}" "MyDpi"
  !insertmacro REMOVE_DATA "$APPDATA\${DATA}"
  !insertmacro REMOVE_DATA "$LOCALAPPDATA\${DATA}"
SectionEnd
