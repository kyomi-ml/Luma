import { useState } from 'react'
import { Blocks, FilePlus2, Trash2 } from 'lucide-react'
import { Button, Modal, Switch } from './panels'
import { call } from './player'
import {
  widgetActions,
  widgetLimit,
  addWidget,
  readWidgets,
  removeWidget,
  toggleWidget,
} from './widgetSdk.mjs'
import './widgets.css'

function WidgetText({ widget }) {
  return (
    <div className="widgetText">
      <small>
        <Blocks aria-hidden="true" size={14} /> Виджет · {widget.id}
      </small>
      <strong>{widget.title}</strong>
      <p>{widget.text}</p>
    </div>
  )
}

export function HomeWidgets({ rows, go }) {
  return (
    <section className="homeWidgets" aria-label="Локальные виджеты">
      {rows.map(({ widget }) => (
        <article className="widgetCard" aria-label={widget.title} key={widget.id}>
          <WidgetText widget={widget} />
          {!!widget.actions.length && (
            <div className="widgetButtons">
              {widget.actions.map((key) => (
                <Button key={key} onClick={() => go(key)}>
                  {widgetActions[key]}
                </Button>
              ))}
            </div>
          )}
        </article>
      ))}
    </section>
  )
}

export function WidgetManager({ records, change }) {
  const [busy, setBusy] = useState(false)
  const [candidate, preview] = useState(null)
  const [removing, confirmRemove] = useState(null)
  const [message, report] = useState('')
  const current = readWidgets(records)
  const save = (homeWidgets, status) => {
    change({ homeWidgets })
    report(status)
  }
  const select = async () => {
    setBusy(true)
    report('')
    try {
      const input = await call('importPrefs')
      if (input === null) return
      try {
        preview(addWidget(current, input).at(-1).widget)
      } catch (error) {
        report(error.message)
      }
    } catch {
      report('Не удалось прочитать виджет. Выберите файл JSON до 100 КБ.')
    } finally {
      setBusy(false)
    }
  }
  const install = () => {
    try {
      save(addWidget(current, candidate), 'Виджет добавлен на главную.')
    } catch (error) {
      report(error.message)
    }
    preview(null)
  }
  return (
    <section className="widgetManager" aria-label="Локальные виджеты">
      <h3>Локальные виджеты</h3>
      <p>
        Карточки с текстом и кнопками на главной. В этом профиле установлено {current.length} из {widgetLimit}
        .
      </p>
      <Button icon={FilePlus2} onClick={select} disabled={busy || current.length >= widgetLimit}>
        {busy ? 'Читаю файл…' : 'Выбрать JSON'}
      </Button>
      <p role="status">{message}</p>
      {current.map(({ widget, enabled }) => (
        <div className="widgetRow" key={widget.id}>
          <Switch
            label={widget.title + ' · ' + widget.id}
            value={enabled}
            onChange={(on) =>
              save(toggleWidget(current, widget.id, on), on ? 'Виджет включён.' : 'Виджет скрыт.')
            }
          />
          <Button icon={Trash2} aria-label={'Удалить ' + widget.title} onClick={() => confirmRemove(widget)}>
            Удалить
          </Button>
        </div>
      ))}
      {candidate && (
        <Modal title="Разрешения виджета" close={() => preview(null)}>
          <div className="widgetCard">
            <WidgetText widget={candidate} />
          </div>
          <p>Разрешить показ этой карточки на главной в текущем профиле?</p>
          <p>
            {candidate.actions.length
              ? 'Кнопки откроют разделы только по нажатию — ' +
                candidate.actions.map((key) => widgetActions[key]).join(', ') +
                '.'
              : 'У этой карточки нет кнопок.'}
          </p>
          <p>Виджет не получает доступ к файлам, сети, аккаунту и истории прослушивания.</p>
          <div className="widgetButtons">
            <Button onClick={() => preview(null)}>Отмена</Button>
            <Button primary onClick={install}>
              Разрешить и добавить
            </Button>
          </div>
        </Modal>
      )}
      {removing && (
        <Modal title="Удалить виджет?" close={() => confirmRemove(null)}>
          <p className="widgetText">
            «{removing.title}» исчезнет из этого профиля. Файл JSON останется на компьютере.
          </p>
          <div className="widgetButtons">
            <Button onClick={() => confirmRemove(null)}>Отмена</Button>
            <Button
              onClick={() => {
                save(removeWidget(current, removing.id), 'Виджет удалён.')
                confirmRemove(null)
              }}
            >
              Удалить виджет
            </Button>
          </div>
        </Modal>
      )}
    </section>
  )
}
