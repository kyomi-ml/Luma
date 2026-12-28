import { Button } from './panels'
import { transferText as text } from './playlistTransferText.mjs'

export function PlaylistDuplicate({ title, count, keep, copy, back, busy }) {
  return (
    <div className="ptDuplicate">
      <p role="status">{text('alreadyHere')}</p>
      <p><bdi>{title}</bdi> · {text('trackCount', count)}</p>
      <div className="hrow actions">
        {back && <Button onClick={back}>{text('back')}</Button>}
        <Button disabled={busy} onClick={copy}>{text(busy ? 'saving' : 'makeCopy')}</Button>
        <Button data-enter primary disabled={busy} onClick={keep}>{text('keep')}</Button>
      </div>
    </div>
  )
}
