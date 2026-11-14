# Regenerates the spoken fixtures with Windows' built-in SAPI voice (no person's voice, no download).
# Run from anywhere: powershell -ExecutionPolicy Bypass -File fixtures/speech/make.ps1
Add-Type -AssemblyName System.Speech
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$texts = [ordered]@{
  'we-did-fractions.wav' = 'We did thirty minutes of fractions and an hour nature walk with June.'
  'narration-river.wav'  = 'The river was fast after the rain. We saw a heron on the bank. It flew away.'
}
$format = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(16000, [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen, [System.Speech.AudioFormat.AudioChannel]::Mono)
foreach ($name in $texts.Keys) {
  $s = New-Object System.Speech.Synthesis.SpeechSynthesizer
  $s.Rate = 0
  $s.SetOutputToWaveFile((Join-Path $here $name), $format)
  $s.Speak($texts[$name])
  $s.Dispose()
}
