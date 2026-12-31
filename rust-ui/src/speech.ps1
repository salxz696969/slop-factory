$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Runtime.WindowsRuntime
[Console]::InputEncoding = [Text.UTF8Encoding]::new($false)
$voice = [Windows.Media.SpeechSynthesis.SpeechSynthesizer,Windows.Media.SpeechSynthesis,ContentType=WindowsRuntime]::new()
$player = [Windows.Media.Playback.MediaPlayer,Windows.Media.Playback,ContentType=WindowsRuntime]::new()
$player.CommandManager.IsEnabled = $false
$player.AutoPlay = $false
try {
    $kind = [Console]::ReadLine()
    if ($kind -eq 'voices') {
        [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
        $voice.GetType()::AllVoices | ForEach-Object { [Console]::WriteLine($_.DisplayName) }
        return
    }
    $text = [Console]::ReadLine() | ConvertFrom-Json
    if ($kind -eq 'file') {
        $file = [IO.File]::OpenRead($text)
        $stream = [IO.WindowsRuntimeStreamExtensions]::AsRandomAccessStream($file)
        $mime = switch ([IO.Path]::GetExtension($text).ToLowerInvariant()) {
            '.mp3' { 'audio/mpeg' }
            '.m4a' { 'audio/mp4' }
            '.wma' { 'audio/x-ms-wma' }
            default { 'audio/' + [IO.Path]::GetExtension($text).Substring(1).ToLowerInvariant() }
        }
        $player.Source = [Windows.Media.Core.MediaSource,Windows.Media.Core,ContentType=WindowsRuntime]::CreateFromStream($stream,$mime)
    } else {
        $female = $voice.GetType()::AllVoices | Where-Object { $_.Language -eq 'en-US' -and $_.Gender -eq 'Female' } | Select-Object -First 1
        if ($female) { $voice.Voice = $female }
        $chosen = $voice.GetType()::AllVoices | Where-Object { 'system:' + $_.DisplayName -eq $env:SLOP_VOICE } | Select-Object -First 1
        if ($chosen) { $voice.Voice = $chosen }
        $folder = Join-Path $env:LOCALAPPDATA 'SlopFactoryVoice'
        $python = Join-Path $folder 'Scripts/python.exe'
        if (!$chosen -and (Test-Path $python) -and (Test-Path (Join-Path $folder 'voice.py'))) {
            try {
                $OutputEncoding = [Text.UTF8Encoding]::new($false)
                $encoded = $text | & $python -I (Join-Path $folder 'voice.py')
                $bytes = [Convert]::FromBase64String($encoded)
                if ($bytes.Length -gt 44) {
                    $memory = [IO.MemoryStream]::new($bytes)
                    $stream = [IO.WindowsRuntimeStreamExtensions]::AsRandomAccessStream($memory)
                }
            } catch { $stream = $null }
        }
        if (!$stream) {
            $op = $voice.SynthesizeTextToStreamAsync($text)
            $asTask = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
                $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1'
            } | Select-Object -First 1
            $stream = $asTask.MakeGenericMethod([Windows.Media.SpeechSynthesis.SpeechSynthesisStream]).Invoke($null,@($op)).GetAwaiter().GetResult()
        }
        $player.Source = [Windows.Media.Core.MediaSource,Windows.Media.Core,ContentType=WindowsRuntime]::CreateFromStream($stream,'audio/wav')
    }
    $session = $player.PlaybackSession
    for ($i=0; $session.NaturalDuration.Ticks -eq 0; $i++) {
        if ($i -gt 200) { throw 'Audio did not open' }
        Start-Sleep -Milliseconds 25
    }
    $duration = [long]$session.NaturalDuration.TotalMilliseconds
    while ($null -ne ($line = [Console]::ReadLine())) {
        $parts = $line.Split(' ')
        if ($parts[0] -eq 'pause') { $player.Pause() }
        if ($parts[0] -eq 'play') { $player.Play() }
        if ($parts[0] -eq 'seek') { $session.Position = [TimeSpan]::FromMilliseconds([long]$parts[1]) }
        if ($parts[0] -eq 'rate') { $session.PlaybackRate = [int]$parts[1] / 100.0 }
        $pos = [long]$session.Position.TotalMilliseconds
        [Console]::WriteLine(([string]$pos + ' ' + $duration))
    }
} finally {
    $player.Dispose()
    if ($stream) { $stream.Dispose() }
    $voice.Dispose()
}
