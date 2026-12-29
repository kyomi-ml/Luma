import { useState, useRef, useEffect } from 'react'
import { Button, Switch } from './panels'
import { call } from './player'
import { uiLocale, tr } from './uiText.mjs'
import { linkText as say } from './mediaLinksText.mjs'
import { discordCoverEnabled, mediaCover } from './mediaState.mjs'
import { listenReport, reportPeriod, reportDocument } from './manualListens.mjs'
import { writer } from './storage.mjs'
import './mediaLinks.css'

function LocalAddress({ label, link, notice }) {
  const field = useRef()
  async function copy() {
    try {
      await navigator.clipboard.writeText(link)
      notice(say('copied'))
    } catch {
      field.current?.focus()
      field.current?.select()
      notice(say('copyManual'))
    }
  }
  return (
    <div className="mediaAddress">
      <input
        className="filter"
        ref={field}
        aria-label={label}
        value={link}
        readOnly
        onFocus={(e) => e.target.select()}
      />
      <Button onClick={copy} aria-label={say('copy') + ' · ' + label}>
        {say('copy')} · {label}
      </Button>
    </div>
  )
}

function ObsPanel({ integration: { obs, toggleObs }, settings, notice }) {
  return (
    <details>
      <summary>
        {say('obs')}
        {obs?.url ? ' · ' + say('active') : ''}
      </summary>
      <div className="mediaDetail">
        <small className="muted">{say(settings.privateMode ? 'hidden' : 'obsNote')}</small>
        {!settings.privateMode && (
          <Button
            onClick={() => {
              void toggleObs()
            }}
          >
            {say(obs?.pending ? 'obsCancel' : obs ? 'obsOff' : 'obsOn')}
          </Button>
        )}
        {obs?.url && !settings.privateMode && (
          <>
            <small>{say('obsDetails')}</small>
            <details key={obs.url}>
              <summary>{say('obsLinks')}</summary>
              <LocalAddress label={say('obsPage')} link={obs.url} notice={notice} />
              <LocalAddress label="JSON" link={obs.json} notice={notice} />
            </details>
          </>
        )}
      </div>
    </details>
  )
}

const formats = {
  lastfm: ['Last.fm', 'CSV'],
  listenbrainz: ['ListenBrainz', 'JSON'],
}
const pageSize = 8
function ListenFiles({ p }) {
  const [report, setReport] = useState(null)
  const [approved, approve] = useState(false)
  const [busy, setBusy] = useState(false)
  const [message, show] = useState('')
  const [page, go] = useState(0)
  const version = useRef(0)
  const pending = useRef(false)
  useEffect(
    () => () => {
      version.current++
    },
    [],
  )
  function clear() {
    version.current++
    pending.current = false
    setBusy(false)
    setReport(null)
    approve(false)
    show('')
    go(0)
  }
  async function preview(kind) {
    if (pending.current) return
    clear()
    const serial = version.current
    pending.current = true
    setBusy(true)
    show('previewing')
    try {
      window.dispatchEvent(new Event('checkpoint'))
      await writer.flush()
      const period = reportPeriod()
      const summary = await call('listenSummary', period)
      if (serial !== version.current) return
      const batch = listenReport(kind, p.journal, summary, period)
      show(batch.items.length ? '' : 'empty')
      if (batch.items.length) setReport(batch)
    } catch {
      if (serial === version.current) show('fail')
    } finally {
      if (serial === version.current) {
        pending.current = false
        setBusy(false)
      }
    }
  }
  async function save() {
    if (!approved || !report || pending.current) return
    const serial = version.current
    pending.current = true
    setBusy(true)
    try {
      const saved = await call('saveDocument', { kind: report.kind, text: reportDocument(report) })
      if (saved === true) p.confirmReport(report)
      if (version.current !== serial) return
      if (saved === true) {
        clear()
        show('saved')
      } else show('cancelled')
    } catch {
      if (version.current === serial) show('saveFail')
    } finally {
      if (version.current === serial) {
        pending.current = false
        setBusy(false)
      }
    }
  }
  const pages = Math.ceil((report?.items.length || 0) / pageSize)
  const [name, format] = formats[report?.kind] || []
  return (
    <details
      onToggle={(e) => {
        if (!e.currentTarget.open) clear()
      }}
    >
      <summary>{say('files')}</summary>
      <div className="mediaDetail">
        <small>{say('fileNote')}</small>
        <small className="muted">{say('criteria')}</small>
        <div className="hrow actions">
          {Object.entries(formats).map(([kind, [label, ext]]) => (
            <Button
              key={kind}
              disabled={busy}
              onClick={() => preview(kind)}
              aria-label={say('preview') + ' · ' + label}
            >
              {label} · {ext}
            </Button>
          ))}
        </div>
        {report && (
          <>
            <strong>
              {say('preview')} · {name} · {say('count')} {report.items.length}
            </strong>
            <ol className="mediaPreview" start={page * pageSize + 1}>
              {report.items.slice(page * pageSize, (page + 1) * pageSize).map((item) => (
                <li key={item.id}>
                  {item.artist} · {item.title}
                  <small className="muted">
                    {new Date(item.at * 1000).toLocaleString(uiLocale())} · {Math.round(item.duration / 1000)}{' '}
                    {say('second')}
                  </small>
                </li>
              ))}
            </ol>
            {pages > 1 && (
              <div className="hrow actions">
                <Button disabled={!page} onClick={() => go(page - 1)}>
                  {say('previous')}
                </Button>
                <span>
                  {page + 1} / {pages}
                </span>
                <Button disabled={page >= pages - 1} onClick={() => go(page + 1)}>
                  {say('next')}
                </Button>
              </div>
            )}
            {report.more && <small className="muted">{say('more')}</small>}
            <Switch label={say('consent') + ' ' + name} value={approved} onChange={approve} />
            <div className="hrow actions">
              <Button disabled={busy || !approved} primary onClick={save}>
                {say('save')} {format}
              </Button>
              <Button disabled={busy} onClick={clear}>
                {say('clear')}
              </Button>
            </div>
          </>
        )}
        {message && <small role="status">{say(message)}</small>}
      </div>
    </details>
  )
}

function WidgetFiles({ settings, change, integration: { widgets }, notice }) {
  const folder = widgets?.folder
  return (
    <details>
      <summary>{say('widgetFiles')}{widgets?.folder ? ' · ' + say('widgetActive') : ''}</summary>
      <div className="mediaDetail">
        <small className="muted">{say('widgetHelp')}</small>
        <Switch label={say('widgetTrack')} value={settings.widgetNow === true}
          onChange={(widgetNow) => change({ widgetNow })} />
        {settings.widgetNow && (
          <>
            <Switch label={say('widgetLyrics')} value={settings.widgetLyrics === true}
              onChange={(widgetLyrics) => change({ widgetLyrics })} />
            {folder ? (
              <>
                <LocalAddress label="JSON" link={folder + '\\now-playing.json'} notice={notice} />
                <LocalAddress label={say('widgetTitle')} link={folder + '\\now-playing.txt'} notice={notice} />
                {settings.widgetLyrics && (
                  <LocalAddress label={say('widgetLine')} link={folder + '\\lyrics.txt'} notice={notice} />
                )}
              </>
            ) : (
              <small role="status">{say(widgets ? 'widgetError' : 'widgetWaiting')}</small>
            )}
          </>
        )}
      </div>
    </details>
  )
}

export function PresenceSettings(props) {
  const { settings, p, change, integration } = props
  const hidden = settings.privateMode ? 'hidden' : p.privateTrack ? 'hiddenSong' : null
  return (
    <>
      <h3>Discord Rich Presence</h3>
      <Switch label={say('discord')} value={settings.discord} onChange={(discord) => change({ discord })} />
      {settings.discord && (
        <>
          <Switch
            label={say('artist')}
            value={settings.discordArtist !== false}
            onChange={(discordArtist) => change({ discordArtist })}
          />
          <Switch
            label={say('cover')}
            value={discordCoverEnabled(settings)}
            onChange={(discordCover) => change({ discordCover })}
          />
          {discordCoverEnabled(settings) && !hidden && p.active && !mediaCover(p.active.cover) && (
            <small className="muted">{say('noPublicCover')}</small>
          )}
          <Switch label={say('discordLyrics')} value={settings.discordLyrics === true}
            onChange={(discordLyrics) => change({ discordLyrics })} />
          {settings.discordLyrics && <small className="muted">{say('discordLimit')}</small>}
        </>
      )}
      <small role="status" className="muted">
        {hidden
          ? say(hidden)
          : tr(integration.status) || say('discordHelp')}
      </small>
      <details>
        <summary>{say('advanced')}</summary>
        <div className="mediaDetail">
          <label className="field">
            Application ID
            <input
              className="filter discordId"
              inputMode="numeric"
              placeholder={tr('ID приложения Discord')}
              value={settings.clientId || ''}
              maxLength={20}
              onChange={(e) => change({ clientId: e.target.value.replace(/\D/g, '') })}
            />
          </label>
          <small className="muted">{say('ownApp')}</small>
        </div>
      </details>
      <h3>{say('windows')}</h3>
      <Switch label={say('smoothLyrics')} value={settings.smoothLyrics === true}
        onChange={(smoothLyrics) => change({ smoothLyrics })} />
      <small className="muted">{say('smoothHelp')}</small>
      {!hidden && (settings.smoothLyrics || (settings.discord && settings.discordLyrics) ||
        (settings.widgetNow && settings.widgetLyrics)) && (
        <div className="mediaLinePreview">
          <small>{say('currentLine')}</small>
          <span>{integration.line || say('noLine')}</span>
        </div>
      )}
      <WidgetFiles {...props} />
      <ObsPanel {...props} />
      {!settings.privateMode && <ListenFiles p={p} />}
    </>
  )
}
