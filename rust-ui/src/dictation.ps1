$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
try {
    Add-Type -AssemblyName System.Speech
    $known = [Speech.Recognition.SpeechRecognitionEngine]::InstalledRecognizers()
    if (!$known.Count) {
        [Console]::WriteLine('failed Add speech recognition for your language in the settings of Windows, under Time & language.')
        return
    }
    $own = $known | Where-Object { $_.Culture.Name -eq (Get-Culture).Name } | Select-Object -First 1
    if (!$own) { $own = $known[0] }
    $engine = [Speech.Recognition.SpeechRecognitionEngine]::new($own)
    $engine.LoadGrammar([Speech.Recognition.DictationGrammar]::new())
    $engine.SetInputToDefaultAudioDevice()
    $null = Register-ObjectEvent $engine SpeechHypothesized -SourceIdentifier part
    $null = Register-ObjectEvent $engine SpeechRecognized -SourceIdentifier said
    $null = Register-ObjectEvent $engine RecognizeCompleted -SourceIdentifier done
    $engine.RecognizeAsync([Speech.Recognition.RecognizeMode]::Multiple)
    # The app closes this input when the person stops.
    $over = [Console]::In.ReadLineAsync()
    $stopping = $false
    while ($true) {
        if (!$stopping -and $over.IsCompleted) {
            $stopping = $true
            $engine.RecognizeAsyncStop()
        }
        $heard = Wait-Event -Timeout 1
        if (!$heard) { continue }
        foreach ($event in @($heard)) {
            Remove-Event -EventIdentifier $event.EventIdentifier
            if ($event.SourceIdentifier -eq 'done') { return }
            [Console]::WriteLine($event.SourceIdentifier + ' ' + $event.SourceEventArgs.Result.Text)
        }
    }
} catch {
    [Console]::WriteLine('failed The microphone could not be used: ' + $_.Exception.Message.Replace("`n", ' '))
}
