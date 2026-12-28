import { queueText as text } from './queueText.mjs'
import './queueTransport.css'

// Keep actions in the existing format line. The inspector can also display
// this row when the compact footer has very little horizontal space.
export function TransportStatus({ p, findFile }) {
  const status = p.transportStatus
  if (!status) return null
  const message = text(status.kind) + (status.attempt ? ' · ' + status.attempt + '/3' : '')
  let action
  let label
  if (status.kind === 'missing' && findFile) {
    action = findFile
    label = text('find')
  } else if (status.kind === 'device' && p.device?.id) {
    action = p.toggle
    label = text('resume')
  } else if (status.retry) {
    action = p.retryTrack
    label = text('retry')
  } else if (p.loading && !p.direct) {
    action = p.toggle
    label = text('cancel')
  }
  const hint = status.kind === 'device' && p.device?.name ? text('resumeOn') + ' ' + p.device.name : label
  return (
    <span className="transportStatus" data-transport={status.kind}>
      <span role="status" title={message}>
        {message}
      </span>
      {action && (
        <button type="button" onClick={action} aria-label={hint} title={hint}>
          {label}
        </button>
      )}
    </span>
  )
}
