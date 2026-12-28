// Hosted Windows runners have no hardware adapter. Use Chromium's software
// GLES driver only in these isolated, local-fixture tests. Normal Chrome and
// the packaged WebView2 keep their own graphics configuration.
export const graphicsTestArgs = [
  '--mute-audio',
  '--disable-background-networking',
  ...(process.env.GITHUB_ACTIONS === 'true' ? ['--use-gl=angle', '--use-angle=swiftshader'] : []),
]
