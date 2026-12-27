import './choice.css'

// Keep native labels, type-ahead, disabled options and assistive technology.
// WebView2 paints our top-layer picker. Older engines retain a native list.
export function Choice({ className = '', children, onKeyDown, ...props }) {
  return (
    <select
      {...props}
      className={'noctChoice ' + className}
      onKeyDown={(event) => {
        if (event.key === 'Escape' && CSS.supports('selector(:open)') && event.currentTarget.matches(':open'))
          event.stopPropagation()
        onKeyDown?.(event)
      }}
    >
      {children}
    </select>
  )
}
