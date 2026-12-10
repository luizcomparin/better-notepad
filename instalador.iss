; Instalador do Better Notepad (Inno Setup 6). Instala só para o usuário atual, sem administrador.
;
; Normalmente é compilado e executado pelo instalar.ps1. À mão:
;   ISCC instalador.iss /DVersao=1.0.0             gera target\instalador\BetterNotepad-Setup.exe
;   ISCC instalador.iss /DVersao=1.0.0 /DTeste     variante com outros nomes, pasta e chaves, para
;                                                  testar instalar e desinstalar sem tocar na real
;
; O que ele grava precisa continuar igual entre versões (pasta, nome do .exe, ProgIDs, AppId): a
; associação de arquivos que o usuário escolheu aponta para eles.

#ifndef Versao
  #define Versao "0.0.0"
#endif

#ifdef Teste
  #define Nome "Better Notepad (teste)"
  #define Chave "BetterNotepadTeste"
  #define Exe "better-notepad-teste.exe"
  #define Saida "BetterNotepad-Setup-teste"
#else
  #define Nome "Better Notepad"
  #define Chave "BetterNotepad"
  #define Exe "better-notepad.exe"
  #define Saida "BetterNotepad-Setup"
#endif

#define Classes "Software\Classes"
#define Capacidades "Software\" + Chave + "\Capabilities"

[Setup]
AppId={#Chave}
AppName={#Nome}
AppVersion={#Versao}
AppVerName={#Nome} {#Versao}
AppPublisher=Luiz Carlos Comparin
AppPublisherURL=https://github.com/luizcomparin/better-notepad
AppSupportURL=https://github.com/luizcomparin/better-notepad/issues
AppUpdatesURL=https://github.com/luizcomparin/better-notepad/releases
VersionInfoVersion={#Versao}
VersionInfoDescription=Instalador do {#Nome}
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\{#Chave}
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
; O .exe em uso é renomeado em [Code]; não precisa pedir para fechar o app.
CloseApplications=no
ChangesAssociations=yes
SetupIconFile=icon.ico
UninstallDisplayIcon={app}\{#Exe}
UninstallDisplayName={#Nome}
WizardStyle=modern
OutputDir=target\instalador
OutputBaseFilename={#Saida}
Compression=lzma2/max
SolidCompression=yes

[Languages]
Name: "pt"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"

[Messages]
FinishedLabelNoIcons=O [name] foi instalado.%n%nPara abrir arquivos .txt com ele por padrão: clique com o botão direito num .txt > Abrir com > Escolher outro aplicativo > [name] > Sempre.
FinishedLabel=O [name] foi instalado.%n%nPara abrir arquivos .txt com ele por padrão: clique com o botão direito num .txt > Abrir com > Escolher outro aplicativo > [name] > Sempre.

[Tasks]
Name: "desktopicon"; Description: "Criar atalho na área de trabalho"; Flags: unchecked

[Files]
Source: "target\release\better-notepad.exe"; DestDir: "{app}"; DestName: "{#Exe}"; Flags: ignoreversion
Source: "LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "THIRD_PARTY_NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion

[InstallDelete]
; Deixado pela instalação antiga, feita só pelo instalar.ps1.
Type: files; Name: "{app}\instalar.ps1"

[Icons]
Name: "{userprograms}\{#Nome}"; Filename: "{app}\{#Exe}"; WorkingDir: "{app}"
Name: "{userdesktop}\{#Nome}"; Filename: "{app}\{#Exe}"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#Exe}"; Description: "Abrir o {#Nome}"; Flags: nowait postinstall skipifsilent

[Registry]
; A instalação antiga, feita só pelo instalar.ps1, tinha a própria entrada em Aplicativos instalados.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Uninstall\{#Chave}"; ValueType: none; Flags: deletekey

; Tipos de arquivo. O app só entra no "Abrir com": o padrão quem escolhe é o usuário, porque o
; Windows não deixa um programa se impor.
Root: HKCU; Subkey: "{#Classes}\{#Chave}.Texto"; ValueType: string; ValueData: "Documento de texto"; Flags: uninsdeletekey
Root: HKCU; Subkey: "{#Classes}\{#Chave}.Texto\DefaultIcon"; ValueType: string; ValueData: """{app}\{#Exe}"",0"
Root: HKCU; Subkey: "{#Classes}\{#Chave}.Texto\shell\open\command"; ValueType: string; ValueData: """{app}\{#Exe}"" ""%1"""
Root: HKCU; Subkey: "{#Classes}\{#Chave}.Markdown"; ValueType: string; ValueData: "Documento Markdown"; Flags: uninsdeletekey
Root: HKCU; Subkey: "{#Classes}\{#Chave}.Markdown\DefaultIcon"; ValueType: string; ValueData: """{app}\{#Exe}"",0"
Root: HKCU; Subkey: "{#Classes}\{#Chave}.Markdown\shell\open\command"; ValueType: string; ValueData: """{app}\{#Exe}"" ""%1"""

; "Abrir com > Escolher outro aplicativo" e o nome mostrado nessa lista.
Root: HKCU; Subkey: "{#Classes}\Applications\{#Exe}"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "{#Nome}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "{#Classes}\Applications\{#Exe}\DefaultIcon"; ValueType: string; ValueData: """{app}\{#Exe}"",0"
Root: HKCU; Subkey: "{#Classes}\Applications\{#Exe}\shell\open\command"; ValueType: string; ValueData: """{app}\{#Exe}"" ""%1"""

; Configurações > Aplicativos > Aplicativos padrão > Better Notepad.
Root: HKCU; Subkey: "Software\{#Chave}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "{#Capacidades}"; ValueType: string; ValueName: "ApplicationName"; ValueData: "{#Nome}"
Root: HKCU; Subkey: "{#Capacidades}"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Substituto leve do Bloco de Notas, com abas, rascunhos e Markdown."
Root: HKCU; Subkey: "{#Capacidades}"; ValueType: string; ValueName: "ApplicationIcon"; ValueData: """{app}\{#Exe}"",0"
Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "{#Nome}"; ValueData: "{#Capacidades}"; Flags: uninsdeletevalue

; Win+R "better-notepad".
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\{#Exe}"; ValueType: string; ValueData: "{app}\{#Exe}"; Flags: uninsdeletekey

; Para cada extensão: o ProgID no "Abrir com", a associação em Aplicativos padrão e o tipo aceito.
#dim Textos[26] {".txt", ".log", ".ini", ".cfg", ".conf", ".csv", ".tsv", ".json", ".jsonc", ".xml", ".yaml", ".yml", ".toml", ".env", ".properties", ".bat", ".cmd", ".ps1", ".sh", ".reg", ".sql", ".diff", ".patch", ".gitignore", ".gitattributes", ".editorconfig"}
#dim Markdowns[2] {".md", ".markdown"}
#define Ext
#define Tipo
#sub Associar
Root: HKCU; Subkey: "{#Classes}\{#Ext}\OpenWithProgids"; ValueType: string; ValueName: "{#Chave}.{#Tipo}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKCU; Subkey: "{#Capacidades}\FileAssociations"; ValueType: string; ValueName: "{#Ext}"; ValueData: "{#Chave}.{#Tipo}"
Root: HKCU; Subkey: "{#Classes}\Applications\{#Exe}\SupportedTypes"; ValueType: string; ValueName: "{#Ext}"; ValueData: ""
#endsub
#define I
#for {I = 0; I < DimOf(Textos); I++} Ext = Textos[I], Tipo = "Texto", Associar
#for {I = 0; I < DimOf(Markdowns); I++} Ext = Markdowns[I], Tipo = "Markdown", Associar

[Code]
const
  ClasseJanela = 'BetterNotepad';

// Apaga as cópias antigas deixadas por atualizações com o app aberto. As que ainda estão em uso
// ficam para a próxima vez.
procedure ApagarAntigos();
var
  Busca: TFindRec;
begin
  if FindFirst(ExpandConstant('{app}\better-notepad.antigo-*.exe'), Busca) then
  try
    repeat
      DeleteFile(ExpandConstant('{app}\') + Busca.Name);
    until not FindNext(Busca);
  finally
    FindClose(Busca);
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Atual: String;
begin
  if CurStep = ssInstall then
  begin
    ApagarAntigos();
    // Um .exe aberto não pode ser sobrescrito, mas pode ser renomeado: as janelas abertas
    // continuam na versão antiga, e a próxima abertura já usa a nova. O caminho do .exe nunca
    // muda, para a associação de arquivos continuar valendo.
    Atual := ExpandConstant('{app}\{#Exe}');
    if FileExists(Atual) then
      RenameFile(Atual, ExpandConstant('{app}\better-notepad.antigo-') +
        GetDateTimeString('yyyymmddhhnnss', #0, #0) + '.exe');
  end
  else if CurStep = ssPostInstall then
    ApagarAntigos();
end;

function InitializeUninstall(): Boolean;
begin
  Result := True;
#ifndef Teste
  while FindWindowByClassName(ClasseJanela) <> 0 do
  begin
    if SuppressibleMsgBox('Feche o Better Notepad antes de desinstalar.', mbError, MB_RETRYCANCEL,
      IDCANCEL) = IDCANCEL then
    begin
      Result := False;
      Exit;
    end;
  end;
#endif
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
  begin
    ApagarAntigos();
    RemoveDir(ExpandConstant('{app}'));
  end;
end;
