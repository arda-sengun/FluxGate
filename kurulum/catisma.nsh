; Aynı sürücüyü kullanan başka bir araç (GoodbyeDPI gibi) varken kurulmaz: ikisi aynı
; paketleri değiştirir ve biri kaldırılırken ötekinin sürücüsünü de durdurabilir.
; scripts/catisma-test.ps1 bu dosyayı başka bir kayıt anahtarıyla sınar.
!ifndef SERVICES
  !define SERVICES 'HKLM "SYSTEM\CurrentControlSet\Services'
!endif

LangString HAS_GOODBYEDPI ${LANG_TURKISH} "Bu bilgisayarda GoodbyeDPI kurulu. ${NAME} ile aynı işi yaptığı için birbirlerini bozabilirler.$\r$\n$\r$\nÖnce onu kaldır: GoodbyeDPI klasöründeki service_remove.cmd dosyasına sağ tıkla, 'Yönetici olarak çalıştır'ı seç. Bitince buradan yeniden dene."
LangString HAS_GOODBYEDPI ${LANG_ENGLISH} "GoodbyeDPI is installed on this PC. It does the same job as ${NAME}, so they can break each other.$\r$\n$\r$\nRemove it first: in the GoodbyeDPI folder, right-click service_remove.cmd and choose 'Run as administrator'. Then retry here."
LangString DRIVER_IN_USE ${LANG_TURKISH} "Başka bir program aynı ağ sürücüsünü kullanıyor:$\r$\n$0$\r$\n$\r$\nGoodbyeDPI ya da benzer bir araç açıksa önce onu kapat. Bitince buradan yeniden dene."
LangString DRIVER_IN_USE ${LANG_ENGLISH} "Another program is using the same network driver:$\r$\n$0$\r$\n$\r$\nIf GoodbyeDPI or a similar tool is running, close it first. Then retry here."

; WinDivert'in kaydı yalnızca sürücü yüklüyken durur. $0: yolu, bizimkiyse ya da yoksa boş.
!macro FOREIGN_DRIVER SERVICE
  ${If} $0 == ""
    ReadRegStr $0 ${SERVICES}\${SERVICE}" "ImagePath"
    StrCpy $1 $0 4
    ${If} $1 == "\??\"
      StrCpy $0 $0 "" 4
    ${EndIf}
    ; Dilden bağımsız karşılaştırma: Türkçe Windows'ta "i" ile "I" eşit sayılmıyor.
    System::Call 'kernel32::CompareStringOrdinal(w r0, i -1, w "$INSTDIR\WinDivert64.sys", i -1, i 1) i .r1'
    ${If} $1 == 2
      StrCpy $0 ""
    ${EndIf}
  ${EndIf}
!macroend

Function CheckConflicts
  ${Do}
    ReadRegStr $0 ${SERVICES}\GoodbyeDPI" "ImagePath"
    ${If} $0 != ""
      StrCpy $2 "$(HAS_GOODBYEDPI)"
    ${Else}
      !insertmacro FOREIGN_DRIVER "WinDivert"
      !insertmacro FOREIGN_DRIVER "WinDivert1.4"
      ${If} $0 == ""
        Return
      ${EndIf}
      StrCpy $2 "$(DRIVER_IN_USE)"
    ${EndIf}
    ${If} ${Cmd} `MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$2" /SD IDCANCEL IDCANCEL`
      SetErrorLevel 1
      Quit
    ${EndIf}
  ${Loop}
FunctionEnd
