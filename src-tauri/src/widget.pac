function FindProxyForURL(url, host) {
  if (url.indexOf('https:') === 0 &&
      (/^(?:(?:w|api|api-v2|on)\.)?soundcloud\.com$/.test(host) ||
        /^(?:a-v2|a1|i[12]|cf-(?:media|hls-media|preview-media|hls-opus-media|hls-aac-media))\.sndcdn\.com$/.test(host))) {
    return 'PROXY 127.0.0.1:{{PORT}}; DIRECT';
  }
  return 'DIRECT';
}
