// Treat copied credentials and paths as private input, never as search text.
// Public music links are parsed separately and only their canonical targets
// can be sent to a service. Keep ordinary song names such as "Password".
export function sensitiveText(input) {
  if (typeof input !== 'string' || input.length > 2048) return true
  const text = input.normalize('NFKC').replace(/\p{Cf}/gu, '')
  return (
    /(?:[a-z][a-z0-9+.-]*:\/|file:|[\\]|(?:^|\s)(?:www\.|[\p{L}\d.-]+\.[\p{L}]{2,24}(?=[\/?#:]|\s|$)|\/|[a-z]:)|[?&](?:token|oauth|key|secret)|[\x00-\x1f\x7f])/iu.test(
      text,
    ) ||
    /(?:^|[^\p{L}\p{N}])(?:authorization|cookie|bearer|oauth|(?:access|refresh|id|oauth|csrf)?[ _-]?token|password|signature|secret|пароль|api[ _-]?key|session(?:[ _-]?id)?)['"]?\s*[:=]/iu.test(
      text,
    ) ||
    /(?:^|\s)(?:bearer|oauth)\s+\S+/i.test(text) ||
    /(?:^|\s)basic\s+[a-z0-9+/]{20,}={0,2}\b/i.test(text)
  )
}
