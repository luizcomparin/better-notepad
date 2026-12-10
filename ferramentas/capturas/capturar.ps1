# Refaz uma captura de tela da página (site/). Abre UMA janela do app com um banco de teste
# (BETTER_NOTEPAD_DATA) e arquivos de exemplo em C:\Users\Public\Documents\Notas (para o nome do
# usuário não aparecer no caminho), captura, fecha e apaga tudo. Avise o usuário antes: a janela
# toma o foco por uns segundos.
#
#   cargo build --release
#   $exe = "$PWD\target\release\better-notepad.exe"
#   foreach ($c in 'grupos', 'markdown', 'imagens', 'visualizador', 'cursores') {
#       powershell -ExecutionPolicy Bypass -File ferramentas\capturas\capturar.ps1 -Cena $c -Exe $exe -Saida "$PWD\site\$c.png"
#   }
#   (a de grupos é a principal: renomeie para site\screenshot.png)
#
# As cenas (abas, grupos, favoritos, textos) ficam em cena.py. Exige Python.
param([string]$Cena, [string]$Exe, [string]$Saida)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
if (-not ('Cap.U' -as [type])) {
Add-Type -Namespace Cap -Name U -MemberDefinition @'
public delegate bool EnumProc(IntPtr h, IntPtr l);
[DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
[DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
[DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
[DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int cx, int cy, uint f);
[DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr p, EnumProc f, IntPtr l);
[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassNameW(IntPtr h, System.Text.StringBuilder s, int n);
[DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr h, int a, out RECT r, int s);
public struct RECT { public int L, T, R, B; }
'@
}
$base = 'C:\Users\Public\Documents\Notas'
$dados = Join-Path $env:TEMP "bn-cena-$Cena"
Remove-Item -Recurse -Force $base, $dados -ErrorAction SilentlyContinue
python -I (Join-Path $PSScriptRoot 'cena.py') $Cena $dados $base
if ($LASTEXITCODE -ne 0) { throw 'cena.py falhou' }

if ($Cena -in 'imagens', 'visualizador') {
    New-Item -ItemType Directory -Force "$base\imagens" | Out-Null
    # Paisagem: céu, sol e montanhas.
    $b = New-Object Drawing.Bitmap 960, 600; $g = [Drawing.Graphics]::FromImage($b); $g.SmoothingMode = 'AntiAlias'
    $ceu = New-Object Drawing.Drawing2D.LinearGradientBrush (New-Object Drawing.Point 0, 0), (New-Object Drawing.Point 0, 600), ([Drawing.Color]::FromArgb(255, 252, 186, 120)), ([Drawing.Color]::FromArgb(255, 120, 150, 220))
    $g.FillRectangle($ceu, 0, 0, 960, 600)
    $g.FillEllipse((New-Object Drawing.SolidBrush ([Drawing.Color]::FromArgb(255, 255, 236, 170))), 620, 120, 130, 130)
    $p = { param($c, $pts) $g.FillPolygon((New-Object Drawing.SolidBrush $c), [Drawing.Point[]]($pts | ForEach-Object { New-Object Drawing.Point $_[0], $_[1] })) }
    & $p ([Drawing.Color]::FromArgb(255, 92, 104, 150)) @(@(0, 600), @(0, 330), @(180, 220), @(360, 340), @(520, 200), @(720, 330), @(960, 240), @(960, 600))
    & $p ([Drawing.Color]::FromArgb(255, 58, 88, 92)) @(@(0, 600), @(0, 430), @(240, 330), @(430, 450), @(640, 350), @(960, 470), @(960, 600))
    & $p ([Drawing.Color]::FromArgb(255, 36, 64, 52)) @(@(0, 600), @(0, 520), @(300, 470), @(620, 540), @(960, 500), @(960, 600))
    $b.Save("$base\imagens\mirante.png"); $g.Dispose(); $b.Dispose()
    # Gráfico de barras.
    $b = New-Object Drawing.Bitmap 800, 500; $g = [Drawing.Graphics]::FromImage($b); $g.SmoothingMode = 'AntiAlias'; $g.TextRenderingHint = 'AntiAlias'
    $g.Clear([Drawing.Color]::White)
    $fonte = New-Object Drawing.Font 'Segoe UI', 16; $titulo = New-Object Drawing.Font 'Segoe UI Semibold', 22
    $g.DrawString('Gastos da viagem (R$)', $titulo, [Drawing.Brushes]::Black, 40, 24)
    $itens = @(@('Hospedagem', 620), @('Combustível', 340), @('Comida', 410), @('Passeios', 180))
    $i = 0; foreach ($it in $itens) { $x = 70 + $i * 180; $h = $it[1] * 0.55
        $g.FillRectangle((New-Object Drawing.SolidBrush ([Drawing.Color]::FromArgb(255, 99, 102, 241))), $x, 430 - $h, 110, $h)
        $g.DrawString([string]$it[1], $fonte, [Drawing.Brushes]::Black, $x + 28, 400 - $h)
        $g.DrawString($it[0], $fonte, [Drawing.Brushes]::DimGray, $x - 6, 440); $i++ }
    $b.Save("$base\imagens\gastos.png"); $g.Dispose(); $b.Dispose()
}

$env:BETTER_NOTEPAD_DATA = $dados
$app = Start-Process $Exe -PassThru
Start-Sleep 3; $app.Refresh(); $h = $app.MainWindowHandle
[void][Cap.U]::SetWindowPos($h, [IntPtr]::Zero, 0, 0, 1100, 700, 0x16); Start-Sleep 1

$script:edits = @()
[void][Cap.U]::EnumChildWindows($h, [Cap.U+EnumProc]{ param($c, $x) $s = New-Object System.Text.StringBuilder 64; [void][Cap.U]::GetClassNameW($c, $s, 64)
    if ("$s" -eq 'Scintilla' -and [Cap.U]::IsWindowVisible($c)) { $script:edits += $c }; $true }, [IntPtr]::Zero)
$edit = $script:edits | Select-Object -First 1
$arquivo = Get-ChildItem $base -Recurse -File | Where-Object Name -in 'viagem.md', 'contatos.json' | Select-Object -First 1 -ExpandProperty FullName
$texto = if ($arquivo) { [IO.File]::ReadAllText($arquivo) } else { '' }
function Get-Byte($i) { [Text.Encoding]::UTF8.GetByteCount($texto.Substring(0, $i)) }

if ($Cena -eq 'cursores') {
    $alvo = '"cidade"'; $i = $texto.IndexOf($alvo); $primeira = $true
    while ($i -ge 0) { $ini = Get-Byte ($i + 1); $fim = $ini + 6
        $msg = if ($primeira) { 2572 } else { 2573 }; [void][Cap.U]::SendMessageW($edit, $msg, [IntPtr]$fim, [IntPtr]$ini); $primeira = $false
        $i = $texto.IndexOf($alvo, $i + 1) }
    Start-Sleep 1
}
if ($Cena -eq 'visualizador') {
    $pos = Get-Byte ($texto.IndexOf('![Vista'))
    [void][Cap.U]::PostMessageW($h, 0x8003, $edit, [IntPtr]($pos + 3)); Start-Sleep 2
}
if ($Cena -eq 'imagens') {
    # Cursor no fim, para não ficar sobre um selo.
    [void][Cap.U]::SendMessageW($edit, 2318, [IntPtr]::Zero, [IntPtr]::Zero); Start-Sleep 1
}

$r = New-Object Cap.U+RECT; [void][Cap.U]::GetWindowRect($h, [ref]$r)
$bmp = New-Object Drawing.Bitmap ($r.R - $r.L), ($r.B - $r.T); $g = [Drawing.Graphics]::FromImage($bmp); $dc = $g.GetHdc(); [void][Cap.U]::PrintWindow($h, $dc, 2); $g.ReleaseHdc($dc)
$f = New-Object Cap.U+RECT; [void][Cap.U]::DwmGetWindowAttribute($h, 9, [ref]$f, 16)
$bmp.Clone((New-Object Drawing.Rectangle ($f.L - $r.L), ($f.T - $r.T), ($f.R - $f.L), ($f.B - $f.T)), $bmp.PixelFormat).Save($Saida)
Stop-Process -Id $app.Id; Start-Sleep 1
Remove-Item -Recurse -Force $base, $dados
"ok $Cena"
