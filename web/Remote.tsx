import { useEffect, useRef, useState } from 'react'
import {
  ArrowDown,
  ArrowLeft,
  ArrowRight,
  ArrowUp,
  Delete,
  Play,
  Send,
  Touchpad,
  Volume1,
  Volume2,
  VolumeX,
} from 'lucide-react'
import type { InputEvent } from './model'

export function Remote({
  send,
  demo,
  backend,
}: {
  send: (event: InputEvent) => Promise<void>
  demo: boolean
  backend: string
}) {
  const [text, setText] = useState('')
  const [error, setError] = useState('')
  const [feedback, setFeedback] = useState('')
  const queue = useRef<InputEvent[]>([])
  const busy = useRef(false)
  const drag = useRef<{ x: number; y: number; total: number; scroll: boolean } | null>(null)
  useEffect(
    () => () => {
      queue.current = []
    },
    [],
  )

  // Combine pending movement and preserve ordering with clicks and keystrokes.
  async function push(event: InputEvent) {
    const last = queue.current.at(-1)
    if (last?.kind === 'move' && event.kind === 'move') {
      last.x += event.x
      last.y += event.y
    } else if (queue.current.length < 20) queue.current.push(event)
    if (busy.current) return
    busy.current = true
    setError('')
    try {
      while (queue.current.length) {
        const next = queue.current.shift()!
        await send(next)
        if (demo)
          setFeedback(
            next.kind === 'key'
              ? next.key
              : next.kind === 'move'
                ? `Move ${next.x}, ${next.y}`
                : next.kind === 'click'
                  ? next.right
                    ? 'Right click'
                    : 'Left click'
                  : next.kind === 'scroll'
                    ? next.up
                      ? 'Scroll up'
                      : 'Scroll down'
                    : 'Text sent',
          )
      }
    } catch (e) {
      setError(String(e))
      queue.current = []
    } finally {
      busy.current = false
    }
  }
  const key = (key: string) => push({ kind: 'key', key })
  return (
    <div className="remote">
      <p>{demo ? 'Simulated input · ' : ''}Tap to click. Drag on the right edge to scroll.</p>
      <div
        className="pad"
        onPointerDown={(e) => {
          if (!e.isPrimary) return
          e.currentTarget.setPointerCapture(e.pointerId)
          drag.current = {
            x: e.clientX,
            y: e.clientY,
            total: 0,
            scroll: e.currentTarget.getBoundingClientRect().right - e.clientX < 50,
          }
        }}
        onPointerMove={(e) => {
          const d = drag.current
          if (!d || !e.isPrimary) return
          const x = Math.round(e.clientX - d.x),
            y = Math.round(e.clientY - d.y)
          if (d.scroll && Math.abs(y) < 15) return
          if (!x && !y) return
          d.x += x
          d.y += y
          d.total += Math.abs(x) + Math.abs(y)
          if (d.scroll) push({ kind: 'scroll', up: y < 0 })
          else push({ kind: 'move', x: x * 2, y: y * 2 })
        }}
        onPointerCancel={() => (drag.current = null)}
        onPointerUp={(e) => {
          if (!e.isPrimary) return
          if (drag.current && !drag.current.scroll && drag.current.total < 4)
            push({ kind: 'click', right: false })
          drag.current = null
        }}
      >
        <Touchpad size={40} />
        <span>{feedback}</span>
        <aside>↕</aside>
      </div>
      <div className="row">
        {[false, true].map((right) => (
          <button key={String(right)} onClick={() => push({ kind: 'click', right })}>
            {right ? 'Right' : 'Left'} click
          </button>
        ))}
      </div>
      <form
        className="row"
        onSubmit={(e) => {
          e.preventDefault()
          if (text) {
            push({ kind: 'text', text })
            setText('')
          }
        }}
      >
        <input
          aria-label="Text to type"
          placeholder={backend === 'uinput' ? 'Type on device (US ASCII)…' : 'Type on device…'}
          pattern={backend === 'uinput' ? '[ -~]+' : undefined}
          title={backend === 'uinput' ? 'Use printable US ASCII characters' : undefined}
          autoCapitalize="off"
          autoCorrect="off"
          spellCheck={false}
          maxLength={64}
          value={text}
          onChange={(e) => setText(e.target.value)}
        />
        <button aria-label="Send text" className="primary">
          <Send size={16} />
        </button>
      </form>
      <div className="row">
        {['Escape', 'Tab', 'Space', 'Enter', 'Backspace'].map((k) => (
          <button aria-label={k} key={k} onClick={() => key(k)}>
            {k === 'Backspace' ? <Delete size={17} /> : k === 'Escape' ? 'Esc' : k}
          </button>
        ))}
      </div>
      {Object.entries({
        arrows: { Left: ArrowLeft, Up: ArrowUp, Down: ArrowDown, Right: ArrowRight },
        media: { Mute: VolumeX, VolumeDown: Volume1, VolumeUp: Volume2, Play: Play },
      }).map(([id, group]) => (
        <div className="row" key={id}>
          {Object.entries(group).map(([k, Icon]) => (
            <button key={k} aria-label={k} onClick={() => key(k)}>
              <Icon size={17} />
            </button>
          ))}
        </div>
      ))}
      {error && <p className="error">{error}</p>}
    </div>
  )
}
