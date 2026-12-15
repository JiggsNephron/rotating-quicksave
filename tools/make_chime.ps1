# Original synthesized chime for Quicksave Ring; GPL-3.0-or-later.
# No recordings or third-party assets. Rebuilds ../quicksave_ring.wav.
$ErrorActionPreference = 'Stop'
$rate = 44100
$duration = 0.38
$count = [int]($rate * $duration)
$path = Join-Path (Split-Path -Parent $PSScriptRoot) 'quicksave_ring.wav'
$stream = [System.IO.File]::Create($path)
$writer = [System.IO.BinaryWriter]::new($stream)
try {
    $writer.Write([Text.Encoding]::ASCII.GetBytes('RIFF'))
    $writer.Write([uint32](36 + 2 * $count))
    $writer.Write([Text.Encoding]::ASCII.GetBytes('WAVEfmt '))
    $writer.Write([uint32]16)
    $writer.Write([uint16]1) # PCM
    $writer.Write([uint16]1) # mono
    $writer.Write([uint32]$rate)
    $writer.Write([uint32](2 * $rate))
    $writer.Write([uint16]2)
    $writer.Write([uint16]16)
    $writer.Write([Text.Encoding]::ASCII.GetBytes('data'))
    $writer.Write([uint32](2 * $count))
    for ($i = 0; $i -lt $count; $i++) {
        $time = $i / [double]$rate
        $value = 0.0
        foreach ($note in @(@(0.0,659.255,0.22), @(0.105,987.767,0.275))) {
            $local = $time - $note[0]
            if ($local -ge 0 -and $local -lt $note[2]) {
                $attack = [Math]::Min(1.0,$local / 0.008)
                $release = [Math]::Min(1.0,($note[2]-$local) / 0.035)
                $env = $attack * $release * [Math]::Exp(-8.0 * $local)
                $value += 0.13 * $env * [Math]::Sin(2 * [Math]::PI * $note[1] * $local)
            }
        }
        $writer.Write([int16][Math]::Round(32767 * $value))
    }
} finally {
    $writer.Dispose()
    $stream.Dispose()
}
Write-Output "Created $path"
