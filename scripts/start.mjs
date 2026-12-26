import { spawn } from 'node:child_process'
import { resolve } from 'node:path'
spawn(resolve('release/noctlume-x64/noctlume.exe'), [], { detached: true, stdio: 'ignore' }).unref()
