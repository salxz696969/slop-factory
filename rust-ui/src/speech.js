// The player for a Mac, run by `osascript`. It speaks the same lines as `speech.ps1`: the kind, the text or path as
// JSON, then one command for each answer "position duration" in milliseconds.
ObjC.import('Foundation')
ObjC.import('AVFoundation')

const shell = Application.currentApplication()
shell.includeStandardAdditions = true
const quoted = text => "'" + text.replace(/'/g, "'\\''") + "'"

const input = $.NSFileHandle.fileHandleWithStandardInput
const output = $.NSFileHandle.fileHandleWithStandardOutput
const UTF8 = 4
const waiting = $.NSMutableData.data

// The next line, or null at the end. A letter can arrive in two halves, so only whole text is taken apart.
let known = ''
function line() {
    for (;;) {
        const end = known.indexOf('\n')
        if (end >= 0) {
            const found = known.slice(0, end)
            known = known.slice(end + 1)
            return found
        }
        const more = input.availableData
        if (more.length == 0) return null
        waiting.appendData(more)
        const text = $.NSString.alloc.initWithDataEncoding(waiting, UTF8)
        if (text.isNil()) continue
        known += text.js
        waiting.setLength(0)
    }
}

const given = name => $.NSProcessInfo.processInfo.environment.objectForKey(name).js || ''

// The voice engine beside the app speaks best. Without it, or without the name of a voice, the Mac's own voice does.
function spoken(text) {
    const folder = shell.doShellScript('mktemp -d')
    try {
        const words = folder + '/words.txt'
        $(text).writeToFileAtomicallyEncodingError(words, true, UTF8, null)
        const wav = folder + '/speech.wav'
        const wanted = given('SLOP_VOICE')
        const system = wanted.startsWith('system:') ? wanted.slice(7) : ''
        const voice = system ? '' : wanted
        const waits = given('SLOP_VOICE_WAITS') ? '--retry 15 --retry-delay 1 --retry-connrefused' : ''
        if (voice) try {
            shell.doShellScript(`curl -s -f -m 120 ${waits} -o ${quoted(wav)} -F ${quoted('text=<' + words)} -F ${quoted('voice_url=' + voice)} http://localhost:8000/tts`)
            const data = $.NSData.dataWithContentsOfFile(wav)
            if (!data.isNil() && data.length > 44) return data
        } catch (error) {}
        const own = folder + '/speech.aiff'
        const say = `say -f ${quoted(words)} -o ${quoted(own)}`
        try {
            shell.doShellScript(system ? `${say} -v ${quoted(system)}` : say)
        } catch (error) {
            // The person removed that voice.
            shell.doShellScript(say)
        }
        return $.NSData.dataWithContentsOfFile(own)
    } finally {
        shell.doShellScript(`rm -r ${quoted(folder)}`)
    }
}

function run() {
    const kind = line()
    const value = JSON.parse(line())
    const data = kind === 'file' ? $.NSData.dataWithContentsOfFile(value) : spoken(value)
    const player = $.AVAudioPlayer.alloc.initWithDataError(data, null)
    player.enableRate = true
    if (!player.prepareToPlay) throw new Error('Audio did not open')
    const duration = Math.floor(player.duration * 1000)
    let plays = false
    for (let command = line(); command !== null; command = line()) {
        const [name, number] = command.split(' ')
        if (name === 'pause') { player.pause; plays = false }
        if (name === 'play') plays = player.play
        if (name === 'seek') player.currentTime = Number(number) / 1000
        if (name === 'rate') player.rate = Math.min(2, Math.max(0.5, Number(number) / 100))
        // At its end the player goes back to the start by itself.
        const at = plays && !player.playing ? duration : Math.floor(player.currentTime * 1000)
        output.writeData($(`${at} ${duration}\n`).dataUsingEncoding(UTF8))
    }
}
