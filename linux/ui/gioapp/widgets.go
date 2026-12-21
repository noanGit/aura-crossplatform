package gioapp

import (
	"image"
	"image/color"
	"math"
	"strconv"
	"strings"
	"time"

	"gioui.org/f32"
	"gioui.org/gesture"
	"gioui.org/io/event"
	giokey "gioui.org/io/key"
	"gioui.org/io/pointer"
	"gioui.org/layout"
	"gioui.org/op"
	"gioui.org/op/clip"
	"gioui.org/op/paint"
	"gioui.org/text"
	"gioui.org/unit"
	"gioui.org/widget"
)

// --- Click handling ---

type clickArea struct {
	hovered      bool
	hoverAmt     float32
	pressed      bool
	pid          pointer.ID
	clicked      bool
	clickPos     f32.Point
	rightClicked bool
	rightPos     f32.Point
	frame        uint64
	sawEvent     bool
}

func (c *clickArea) update(gtx layout.Context) {
	c.clicked = false
	c.rightClicked = false
	c.sawEvent = false
	for {
		ev, ok := gtx.Event(pointer.Filter{
			Target: c,
			Kinds:  pointer.Enter | pointer.Leave | pointer.Press | pointer.Release | pointer.Cancel,
		})
		if !ok {
			break
		}
		c.sawEvent = true
		pe, ok := ev.(pointer.Event)
		if !ok {
			continue
		}
		switch pe.Kind {
		case pointer.Enter:
			c.hovered = true
		case pointer.Leave:
			c.hovered = false
			if c.pressed {
				c.pressed = false
				c.pid = 0
			}
		case pointer.Cancel:
			c.pressed = false
			c.hovered = false
			c.pid = 0
		case pointer.Press:
			if pe.Buttons == pointer.ButtonSecondary {
				c.rightClicked = true
				c.rightPos = pe.Position
				continue
			}
			if pe.Buttons == pointer.ButtonPrimary {
				c.pressed = true
				c.pid = pe.PointerID
			}
		case pointer.Release:
			if c.pressed && pe.PointerID == c.pid {
				c.pressed = false
				c.pid = 0
				c.clicked = true
				c.clickPos = pe.Position
			}
		}
	}
}

func (c *clickArea) hoverT() float32 {
	if c == nil {
		return 0
	}
	return smoothHover01(c.hoverAmt)
}

// stepHover advances a linear hover progress toward target and returns the
// eased visual progress. The same duration is used for hover-in and hover-out
// so every hover effect appears and fades smoothly.
func (u *UI) stepHover(current *float32, target bool) float32 {
	dt := u.frameDT
	if dt <= 0 || dt > 200*time.Millisecond {
		dt = time.Second / 60
	}
	step := float32(dt.Seconds()) / hoverAnimDuration
	want := float32(0)
	if target {
		want = 1
	}
	if *current < want {
		*current += step
		if *current > want {
			*current = want
		}
	} else if *current > want {
		*current -= step
		if *current < want {
			*current = want
		}
	}
	if *current != want {
		u.needsAnimation = true
	}
	return smoothHover01(*current)
}

func (u *UI) advanceHover() {
	for _, c := range u.clicks {
		if c == nil {
			continue
		}
		u.stepHover(&c.hoverAmt, c.hovered)
	}
}

// fillHoverRRect draws c faded by hover progress t.
func fillHoverRRect(gtx layout.Context, r image.Rectangle, radius int, c color.NRGBA, t float32) {
	if t <= 0.001 {
		return
	}
	fillRRect(gtx, r, radius, fadeAlpha(c, t))
}

func (u *UI) clickState(key string) *clickArea {
	c := u.clicks[key]
	if c == nil {
		c = &clickArea{}
		u.clicks[key] = c
	}
	return c
}

// clearStaleClickStates drops hover/press state for interactive areas that
// were not laid out in the current frame. Without this, hiding a card or
// navigating away can leave a stale hover state behind when its key returns.
func (u *UI) clearStaleClickStates() {
	for key, c := range u.clicks {
		if c == nil || c.frame == u.frameID {
			continue
		}
		c.hovered = false
		c.hoverAmt = 0
		c.pressed = false
		c.pid = 0
		c.clicked = false
		c.rightClicked = false
		// Drop very old entries so dynamically generated list keys do not
		// accumulate in memory for the lifetime of the app.
		if c.frame > 0 && u.frameID > c.frame+600 {
			delete(u.clicks, key)
		}
	}
}

// clickable lays out w and registers a pointer hit area with hover/press state.
// bg, if non-nil, is drawn beneath the content using the final dimensions.
func (u *UI) clickable(gtx layout.Context, key string, w layout.Widget, bg func(gtx layout.Context, size image.Point, c *clickArea)) (layout.Dimensions, *clickArea) {
	c := u.clickState(key)
	c.update(gtx)
	if c.sawEvent {
		u.invalidateOnce = true
	}
	c.frame = u.frameID
	m := op.Record(gtx.Ops)
	dims := w(gtx)
	call := m.Stop()
	if bg != nil {
		bg(gtx, dims.Size, c)
	}
	area := clip.Rect(image.Rectangle{Max: dims.Size}).Push(gtx.Ops)
	event.Op(gtx.Ops, c)
	if !c.pressed || c.hovered {
		pointer.CursorPointer.Add(gtx.Ops)
	}
	call.Add(gtx.Ops)
	area.Pop()
	return dims, c
}

// --- Buttons ---

type buttonSpec struct {
	Label       string
	Icon        string
	IconSize    int
	W, H        int
	Accent      bool
	Flat        bool
	Active      bool
	Disabled    bool
	Round       bool
	TextSize    unit.Sp
	IconColor   string
	Filled      bool
	HasIconTint bool
	IconTint    color.NRGBA
	BgColor     color.NRGBA
	HasBgColor  bool
}

func (u *UI) buttonDims(spec buttonSpec, icon image.Point) image.Point {
	padX, padY := 12, 8
	if spec.Flat {
		padX, padY = 8, 6
	}
	textW, textH := 0, 0
	if spec.Label != "" {
		size := spec.TextSize
		if size == 0 {
			size = 13
		}
		textW = int(float64(len([]rune(spec.Label))) * float64(size) * 7.2)
		textH = int(float64(size) * 1.4)
	}
	contentW := textW
	contentH := textH
	if spec.Icon != "" {
		sz := icon.Y
		if sz == 0 {
			sz = 18
		}
		contentW += sz
		if textW > 0 {
			contentW += 8
		}
		if sz > contentH {
			contentH = sz
		}
	}
	W := spec.W
	if W == 0 {
		W = contentW + padX*2
		if W < 20 {
			W = 34
		}
	}
	H := spec.H
	if H == 0 {
		H = contentH + padY*2
		if H < 32 {
			H = 32
		}
	}
	return image.Pt(W, H)
}

func buttonBg(spec buttonSpec, th uiTheme) func(gtx layout.Context, size image.Point, c *clickArea) {
	return func(gtx layout.Context, size image.Point, c *clickArea) {
		r := image.Rectangle{Max: size}
		radius := 8
		if spec.Round {
			radius = size.Y / 2
		}
		t := c.hoverT()
		if spec.HasBgColor {
			col := spec.BgColor
			col = hoverMix(col, colText, 0.08*t)
			if c.pressed {
				col = lerpN(col, colBase, 0.10)
			}
			fillRRect(gtx, r, radius, col)
			return
		}
		if spec.Accent {
			base := hoverMix(th.accent, colText, 0.10*t)
			if c.pressed {
				base = lerpN(base, colBase, 0.12)
			}
			if spec.Disabled {
				base = withAlpha(base, 0x66)
			}
			fillRRect(gtx, r, radius, base)
			return
		}
		if spec.Active {
			fillRRect(gtx, r, radius, withAlpha(th.accent, 0x28))
			return
		}
		if spec.Flat {
			if c.pressed || t > 0.001 {
				a := lerpByte(0, 0x12, t)
				if c.pressed {
					a = 0x20
				}
				if a > 0 {
					fillRRect(gtx, r, radius, surfaceA(a))
				}
			}
			return
		}
		// macOS-style secondary button: primary colour at 10% opacity.
		a := lerpByte(0x1B, 0x26, t)
		if c.pressed {
			a = 0x14
		}
		if spec.Disabled {
			a = 0x0E
		}
		fillRRect(gtx, r, radius, surfaceA(a))
		strokeRRect(gtx, image.Rect(0, 0, size.X-1, size.Y-1), radius, 1, surfaceA(0x0C))
	}
}

// button draws a button and invokes onClick when clicked.
func (u *UI) button(gtx layout.Context, key string, spec buttonSpec, th uiTheme, onClick func()) (layout.Dimensions, *clickArea) {
	iconSize := spec.IconSize
	if iconSize == 0 {
		iconSize = 18
	}
	iconColor := spec.IconColor
	if iconColor == "" {
		if spec.Accent {
			iconColor = contrastIconName(th)
		} else if spec.Disabled {
			iconColor = iconMuted
		} else if spec.Flat {
			iconColor = iconLight
		} else {
			iconColor = iconLight
		}
	}
	textColor := colText
	if spec.Accent {
		textColor = th.accentFg
	} else if spec.Disabled {
		textColor = colFaint
	} else if spec.Flat {
		textColor = colTextDim
	}
	drawButtonIcon := func(g layout.Context) layout.Dimensions {
		if spec.HasIconTint {
			return u.drawIconTint(g, spec.Icon, iconSize, spec.IconTint)
		}
		return u.drawIcon(g, spec.Icon, iconSize, iconColor)
	}
	content := func(gtx layout.Context) layout.Dimensions {
		inner := func(gtx layout.Context) layout.Dimensions {
			if spec.Icon != "" && spec.Label != "" {
				return row(gtx, 8,
					func(gtx layout.Context) layout.Dimensions {
						return drawButtonIcon(gtx)
					},
					func(gtx layout.Context) layout.Dimensions {
						return u.drawText(gtx, spec.Label, textOptions{size: buttonTextSize(spec), color: textColor})
					},
				)
			}
			if spec.Icon != "" {
				return drawButtonIcon(gtx)
			}
			return u.drawText(gtx, spec.Label, textOptions{size: buttonTextSize(spec), color: textColor})
		}
		if spec.W > 0 || spec.H > 0 {
			W, H := spec.W, spec.H
			if W <= 0 {
				W = 34
			}
			if H <= 0 {
				H = 34
			}
			gtx.Constraints = layout.Exact(image.Pt(W, H))
			m := op.Record(gtx.Ops)
			g2 := gtx
			g2.Constraints = layout.Constraints{Min: image.Point{}, Max: image.Pt(W, H)}
			d := inner(g2)
			call := m.Stop()
			off := op.Offset(image.Pt((W-d.Size.X)/2, (H-d.Size.Y)/2)).Push(gtx.Ops)
			call.Add(gtx.Ops)
			off.Pop()
			return layout.Dimensions{Size: image.Pt(W, H)}
		}
		padX, padY := 12, 8
		if spec.Flat {
			padX, padY = 8, 6
		}
		return layout.Inset{Left: unit.Dp(float32(padX) * 0.75), Right: unit.Dp(float32(padX) * 0.75), Top: unit.Dp(float32(padY) * 0.75), Bottom: unit.Dp(float32(padY) * 0.75)}.Layout(gtx, inner)
	}
	iconPt := image.Point{X: iconSize, Y: iconSize}
	if e := u.images.icon(spec.Icon, iconSize, iconColor); e != nil {
		iconPt = e.size
	}
	_ = iconPt
	dims, c := u.clickable(gtx, key, content, buttonBg(spec, th))
	if c.clicked && !spec.Disabled && onClick != nil {
		onClick()
	}
	return dims, c
}

func buttonTextSize(spec buttonSpec) unit.Sp {
	if spec.TextSize != 0 {
		return spec.TextSize
	}
	return 15
}

func contrastIconName(th uiTheme) string {
	lum := 0.2126*float64(th.accentFg.R) + 0.7152*float64(th.accentFg.G) + 0.0722*float64(th.accentFg.B)
	if lum > 128 {
		return iconLight
	}
	return iconDark
}

// iconButton is a convenience wrapper for square icon buttons.
func (u *UI) iconButton(gtx layout.Context, key, icon string, size int, th uiTheme, active bool, onClick func()) bool {
	spec := buttonSpec{Icon: icon, IconSize: 18, W: size, H: size, Flat: true, Active: active}
	if icon == "" {
		return false
	}
	_, c := u.button(gtx, key, spec, th, onClick)
	return c.clicked
}

// --- Editors ---

type editorState struct {
	ed           widget.Editor
	hint         string
	secret       bool
	initialized  bool
	wasFocused   bool
	focusRequest bool
	lastText     string
}

func (u *UI) editorState(key string) *editorState {
	st := u.editors[key]
	if st == nil {
		st = &editorState{}
		u.editors[key] = st
	}
	return st
}

func (u *UI) requestFocus(key string) {
	st := u.editorState(key)
	st.focusRequest = true
}

func (u *UI) editorText(key string) string {
	return u.editorState(key).ed.Text()
}

func (u *UI) setEditorText(key, text string) {
	st := u.editorState(key)
	st.ed.SetText(text)
}

func (u *UI) focusWrap(gtx layout.Context, key string, content layout.Widget, onFocus func()) layout.Dimensions {
	c := u.clickState("focuswrap:" + key)
	c.update(gtx)
	if c.sawEvent {
		u.invalidateOnce = true
	}
	c.frame = u.frameID
	m := op.Record(gtx.Ops)
	dims := content(gtx)
	call := m.Stop()
	area := clip.Rect(image.Rectangle{Max: dims.Size}).Push(gtx.Ops)
	event.Op(gtx.Ops, c)
	pointer.CursorText.Add(gtx.Ops)
	call.Add(gtx.Ops)
	area.Pop()
	if c.clicked && onFocus != nil {
		onFocus()
	}
	return dims
}

func (u *UI) drawEditor(gtx layout.Context, key, hint string, w, h int, secret bool, th uiTheme, fontSize unit.Sp, onChange func(string), onSubmit func(string), onFocus func(), onBlur func()) layout.Dimensions {
	return u.focusWrap(gtx, "editor:"+key, func(g layout.Context) layout.Dimensions {
		return u.drawEditorContent(g, key, hint, w, h, secret, th, fontSize, onChange, onSubmit, onFocus, onBlur)
	}, func() {
		u.editorState(key).focusRequest = true
	})
}

func (u *UI) drawEditorContent(gtx layout.Context, key, hint string, w, h int, secret bool, th uiTheme, fontSize unit.Sp, onChange func(string), onSubmit func(string), onFocus func(), onBlur func()) layout.Dimensions {
	st := u.editorState(key)
	if !st.initialized {
		st.initialized = true
		st.ed.SingleLine = true
		st.ed.Submit = true
		st.ed.WrapPolicy = text.WrapWords
	}
	if secret {
		st.ed.Mask = '•'
	} else {
		st.ed.Mask = 0
	}
	if st.focusRequest {
		gtx.Execute(giokey.FocusCmd{Tag: &st.ed})
		st.focusRequest = false
	}
	for {
		ev, ok := st.ed.Update(gtx)
		if !ok {
			break
		}
		u.invalidateOnce = true
		switch ev.(type) {
		case widget.ChangeEvent:
			if onChange != nil {
				onChange(st.ed.Text())
			}
		case widget.SubmitEvent:
			if onSubmit != nil {
				onSubmit(st.ed.Text())
			}
		}
	}
	if fontSize == 0 {
		fontSize = 14
	}
	focused := gtx.Focused(&st.ed)
	r := image.Rect(0, 0, w, h)
	gradientRRect(gtx, r, 9, color.NRGBA{R: 0x18, G: 0x17, B: 0x1D, A: 0xE0}, color.NRGBA{R: 0x10, G: 0x0F, B: 0x14, A: 0xE8})
	if focused {
		strokeRRect(gtx, image.Rect(0, 0, w-1, h-1), 9, float32(maxInt(1, gtx.Dp(unit.Dp(1.5)))), withAlpha(th.accent, 0xB0))
	} else {
		strokeRRect(gtx, image.Rect(0, 0, w-1, h-1), 9, 1, colGlassEdge)
		strokeRRect(gtx, image.Rect(0, 0, w-1, h-1), 9, 1, colGlassHi)
	}
	padX := gtx.Dp(unit.Dp(10))
	textY := (h - gtx.Sp(fontSize) - gtx.Dp(unit.Dp(2))) / 2
	if textY < 0 {
		textY = 0
	}
	if st.ed.Len() == 0 && hint != "" {
		u.drawTextAt(gtx, padX, textY, hint, textOptions{size: fontSize, color: colFaint, truncate: true})
	}
	textMatMacro := op.Record(gtx.Ops)
	paint.ColorOp{Color: colText}.Add(gtx.Ops)
	textMat := textMatMacro.Stop()
	selMatMacro := op.Record(gtx.Ops)
	paint.ColorOp{Color: withAlpha(th.accent, 0x66)}.Add(gtx.Ops)
	selMat := selMatMacro.Stop()
	innerClip := image.Rect(padX, 0, w-padX, h)
	area := clip.Rect(innerClip).Push(gtx.Ops)
	trans := op.Offset(image.Pt(padX, textY)).Push(gtx.Ops)
	g2 := gtx
	innerW := maxInt(1, w-padX*2)
	lineH := gtx.Sp(fontSize) + gtx.Dp(unit.Dp(6))
	if lineH > h-textY {
		lineH = maxInt(8, h-textY)
	}
	g2.Constraints = layout.Constraints{Min: image.Pt(innerW, lineH), Max: image.Pt(innerW, lineH)}
	st.ed.Layout(g2, u.shaper, textFont(false), fontSize, textMat, selMat)
	trans.Pop()
	area.Pop()
	if focused && !st.wasFocused && onFocus != nil {
		onFocus()
	}
	if !focused && st.wasFocused && onBlur != nil {
		onBlur()
	}
	st.wasFocused = focused
	return layout.Dimensions{Size: image.Pt(w, h)}
}

// --- Slider ---

type sliderState struct {
	dragging  bool
	pid       pointer.ID
	dragValue float32
	hovered   bool
	hoverAmt  float32
	hasDrag   bool
}

func (u *UI) sliderState(key string) *sliderState {
	st := u.sliders[key]
	if st == nil {
		st = &sliderState{}
		u.sliders[key] = st
	}
	return st
}

// drawSlider renders a horizontal slider and returns the displayed fraction.
// onChange is called live while dragging/pressing; onRelease when released.
func (u *UI) drawSlider(gtx layout.Context, key string, w, h int, value float32, th uiTheme, enabled bool, onChange func(float32), onRelease func(float32)) float32 {
	st := u.sliderState(key)
	value = clampF(value, 0, 1)
	for {
		ev, ok := gtx.Event(pointer.Filter{
			Target: st,
			Kinds:  pointer.Enter | pointer.Leave | pointer.Press | pointer.Drag | pointer.Release | pointer.Cancel,
		})
		if !ok {
			break
		}
		u.invalidateOnce = true
		pe, ok := ev.(pointer.Event)
		if !ok {
			continue
		}
		switch pe.Kind {
		case pointer.Enter:
			st.hovered = true
		case pointer.Leave:
			st.hovered = false
		case pointer.Cancel:
			if st.dragging {
				st.dragging = false
				st.hasDrag = false
			}
		case pointer.Press:
			if !enabled {
				break
			}
			if pe.Buttons == pointer.ButtonPrimary || pe.Source == pointer.Touch {
				st.dragging = true
				st.pid = pe.PointerID
				st.hasDrag = true
				v := sliderFractionAt(w, pe.Position.X)
				st.dragValue = v
				if onChange != nil {
					onChange(v)
				}
			}
		case pointer.Drag:
			if !st.dragging || pe.PointerID != st.pid || !enabled {
				break
			}
			v := sliderFractionAt(w, pe.Position.X)
			st.dragValue = v
			if onChange != nil {
				onChange(v)
			}
		case pointer.Release:
			if st.dragging && pe.PointerID == st.pid {
				st.dragging = false
				v := sliderFractionAt(w, pe.Position.X)
				st.dragValue = v
				if onChange != nil {
					onChange(v)
				}
				if onRelease != nil {
					onRelease(v)
				}
			}
		}
	}
	frac := value
	if st.dragging || st.hasDrag && st.dragging {
		frac = st.dragValue
	}
	if !st.dragging {
		st.hasDrag = false
	}
	if st.dragging {
		frac = st.dragValue
	}
	// draw track
	cy := h / 2
	hover := u.stepHover(&st.hoverAmt, st.hovered || st.dragging)
	thumbR := gtx.Dp(unit.Dp(6.5 + hover))
	if thumbR < 4 {
		thumbR = 4
	}
	trackH := gtx.Dp(unit.Dp(4))
	if trackH < 2 {
		trackH = 2
	}
	left := thumbR
	right := w - thumbR
	if right <= left {
		right = left + 1
	}
	track := image.Rect(left, cy-trackH/2, right, cy-trackH/2+trackH)
	fillRRect(gtx, track, trackH/2, colTrackBg)
	tx := left + int(frac*float32(right-left))
	if tx > left && enabled {
		fillRRect(gtx, image.Rect(left, track.Min.Y, tx, track.Max.Y), trackH/2, withAlpha(th.accent, 0xF0))
	}
	// macOS-style white knob with a soft shadow.
	if enabled {
		fillRRect(gtx, image.Rect(tx-thumbR-1, cy-thumbR, tx+thumbR+1, cy+thumbR+3), thumbR+2, color.NRGBA{R: 0, G: 0, B: 0, A: 0x38})
		fillRRect(gtx, image.Rect(tx-thumbR, cy-thumbR, tx+thumbR, cy+thumbR), thumbR, color.NRGBA{R: 0xF7, G: 0xF7, B: 0xFA, A: 0xFF})
	} else {
		fillRRect(gtx, image.Rect(tx-thumbR, cy-thumbR, tx+thumbR, cy+thumbR), thumbR, color.NRGBA{R: 0x7A, G: 0x7A, B: 0x82, A: 0xFF})
	}
	area := clip.Rect(image.Rect(0, 0, w, h)).Push(gtx.Ops)
	event.Op(gtx.Ops, st)
	if enabled {
		pointer.CursorPointer.Add(gtx.Ops)
	}
	area.Pop()
	return frac
}

func sliderFractionAt(w int, x float32) float32 {
	// Approximate thumb radius in pixels (UI scale is close to 1; use 6px).
	left := float32(6)
	right := float32(w - 6)
	if right <= left {
		return 0
	}
	v := (x - left) / (right - left)
	if v < 0 {
		v = 0
	} else if v > 1 {
		v = 1
	}
	return v
}

// --- Switch ---

func drawSwitchView(gtx layout.Context, W, H int, on bool, th uiTheme) {
	r := image.Rect(0, 0, W, H)
	var track color.NRGBA
	if on {
		track = th.accent
	} else {
		track = color.NRGBA{R: 0x3A, G: 0x37, B: 0x42, A: 0xE0}
	}
	fillRRect(gtx, r, H/2, track)
	strokeRRect(gtx, image.Rect(0, 0, W-1, H-1), H/2, 1, whiteA(0x28))
	knobX := 3
	if on {
		knobX = W - 21
	}
	knob := image.Rect(knobX, 3, knobX+18, 21)
	fillRRect(gtx, knob, 9, color.NRGBA{R: 0xF7, G: 0xF5, B: 0xFA, A: 0xFF})
}

func (u *UI) drawSwitch(gtx layout.Context, key string, on bool, th uiTheme, onToggle func(bool)) layout.Dimensions {
	W, H := 42, 24
	content := func(gtx layout.Context) layout.Dimensions {
		return layout.Dimensions{Size: image.Pt(W, H)}
	}
	dims, c := u.clickable(gtx, key, content, func(gtx layout.Context, size image.Point, c *clickArea) {
		drawSwitchView(gtx, W, H, on, th)
	})
	if c.clicked && onToggle != nil {
		onToggle(!on)
	}
	return dims
}

// --- Scroll area ---

const virtualListBuffer = 4

// visibleItemRange returns the half-open item range intersecting the viewport
// expanded by buffer items on both sides. itemStartY is the content-space y of
// item zero and itemHeight is the distance between item starts.
func visibleItemRange(total, itemStartY, itemHeight, viewportOff, viewportH, buffer int) (start, end int) {
	if total <= 0 || itemHeight <= 0 {
		return 0, 0
	}
	relTop := viewportOff - itemStartY
	relBottom := relTop + viewportH
	lo := relTop - buffer*itemHeight
	hi := relBottom + buffer*itemHeight
	if hi <= 0 || lo >= total*itemHeight {
		return 0, 0
	}
	start = 0
	if lo > 0 {
		start = lo / itemHeight
	}
	end = total
	if hi < total*itemHeight {
		end = (hi + itemHeight - 1) / itemHeight
	}
	if start < 0 {
		start = 0
	}
	if end > total {
		end = total
	}
	if end < start {
		return 0, 0
	}
	return start, end
}

// cullItems returns the item range to render for a list or grid whose widget
// begins at content-space y = u.layoutOriginY. Without an active scroll
// viewport it returns the full range.
func (u *UI) cullItems(total, localStartY, itemHeight, buffer int) (start, end int) {
	if !u.renderViewportActive {
		return 0, total
	}
	return visibleItemRange(total, u.layoutOriginY+localStartY, itemHeight, u.renderViewportOff, u.renderViewportH, buffer)
}

type scrollState struct {
	scroll      gesture.Scroll
	offset      float32
	target      float32
	contentH    int
	viewportH   int
	barDragging bool
	barPid      pointer.ID
	barGrab     float32
	barHovered  bool
	barHoverAmt float32
	lastStep    time.Time
}

type themeHolder struct {
	theme uiTheme
}

func (u *UI) scrollState(key string) *scrollState {
	st := u.scrolls[key]
	if st == nil {
		st = &scrollState{}
		u.scrolls[key] = st
	}
	return st
}

func (u *UI) scrollArea(gtx layout.Context, key string, content layout.Widget) layout.Dimensions {
	var call op.CallOp
	return u.scrollAreaWith(gtx, key,
		func(cgtx layout.Context, viewportH int) int {
			m := op.Record(cgtx.Ops)
			dims := content(cgtx)
			call = m.Stop()
			return dims.Size.Y
		},
		func(gtx layout.Context, off, contentW, viewportH int) {
			call.Add(gtx.Ops)
		},
	)
}

// virtualScrollArea is the virtualized counterpart of scrollArea. The caller
// supplies the total content height up front and draws only the rows/lines
// intersecting the viewport (plus its own buffer) inside draw. gtx passed to
// draw is already clipped to the viewport, scroll-transformed, and has content
// width constraints; absolute content coordinates are expected.
func (u *UI) virtualScrollArea(gtx layout.Context, key string, totalHeight func(contentW, viewportH int) int, draw func(gtx layout.Context, off, contentW, viewportH int)) layout.Dimensions {
	return u.scrollAreaWith(gtx, key,
		func(cgtx layout.Context, viewportH int) int {
			return totalHeight(cgtx.Constraints.Max.X, viewportH)
		},
		draw,
	)
}

func (u *UI) scrollAreaWith(gtx layout.Context, key string, measure func(cgtx layout.Context, viewportH int) int, draw func(gtx layout.Context, off, contentW, viewportH int)) layout.Dimensions {
	st := u.scrollState(key)
	w := gtx.Constraints.Max.X
	h := gtx.Constraints.Max.Y
	if w <= 0 {
		w = gtx.Constraints.Min.X
	}
	if h <= 0 {
		h = gtx.Constraints.Min.Y
	}
	// pointer events on scrollbar
	maxOffPrev := st.contentH - st.viewportH
	var thumbHPrev, thumbYPrev int
	if maxOffPrev > 0 && st.viewportH > 0 {
		thumbHPrev = maxInt(18, int(float32(st.viewportH)*float32(st.viewportH)/float32(st.contentH)))
		if thumbHPrev > st.viewportH {
			thumbHPrev = st.viewportH
		}
		thumbYPrev = int(st.offset / float32(maxOffPrev) * float32(st.viewportH-thumbHPrev))
	}
	for {
		ev, ok := gtx.Event(pointer.Filter{
			Target: st,
			Kinds:  pointer.Enter | pointer.Leave | pointer.Press | pointer.Drag | pointer.Release | pointer.Cancel,
		})
		if !ok {
			break
		}
		u.invalidateOnce = true
		pe, ok := ev.(pointer.Event)
		if !ok {
			continue
		}
		switch pe.Kind {
		case pointer.Enter:
			st.barHovered = true
		case pointer.Leave:
			st.barHovered = false
		case pointer.Cancel:
			st.barDragging = false
		case pointer.Press:
			if maxOffPrev <= 0 || thumbHPrev <= 0 {
				break
			}
			if pe.Buttons != pointer.ButtonPrimary && pe.Source != pointer.Touch {
				break
			}
			y := int(pe.Position.Y)
			if y >= thumbYPrev && y <= thumbYPrev+thumbHPrev {
				st.barGrab = float32(y - thumbYPrev)
			} else {
				st.barGrab = float32(thumbHPrev / 2)
				newThumbY := float32(y) - st.barGrab
				st.setBarOffset(newThumbY, thumbHPrev, maxOffPrev)
			}
			st.barDragging = true
			st.barPid = pe.PointerID
			st.scroll.Stop()
		case pointer.Drag:
			if st.barDragging && pe.PointerID == st.barPid && maxOffPrev > 0 {
				newThumbY := pe.Position.Y - st.barGrab
				st.setBarOffset(newThumbY, thumbHPrev, maxOffPrev)
			}
		case pointer.Release:
			if st.barDragging && pe.PointerID == st.barPid {
				st.barDragging = false
			}
		}
	}
	// wheel/touch scrolling
	big := pointer.ScrollRange{Min: -(1 << 24), Max: 1 << 24}
	delta := st.scroll.Update(gtx.Metric, gtx.Source, gtx.Now, gesture.Vertical, pointer.ScrollRange{}, big)
	if delta != 0 {
		u.invalidateOnce = true
	}
	manualLyricsScroll := false
	if key == "np:lyrics" || key == "pane:lyrics" {
		if delta != 0 || st.scroll.State() == gesture.StateDragging || st.barDragging {
			manualLyricsScroll = true
			if u.lyricManual == nil {
				u.lyricManual = map[string]time.Time{}
			}
			u.lyricManual[key] = gtx.Now
		}
	}
	if !st.barDragging {
		st.target += float32(delta)
	}
	if manualLyricsScroll {
		// A manual scroll wins over an in-flight auto-follow request.
		delete(u.scrollRequests, key)
	}
	// Reserve a gutter on the right for the visible scrollbar so it never
	// covers content (for example the Time column of a song table).
	hideBar := key == "np:lyrics" || key == "pane:lyrics"
	barW := gtx.Dp(unit.Dp(8))
	if barW < 4 {
		barW = 4
	}
	contentW := w
	if !hideBar {
		gutter := barW + gtx.Dp(unit.Dp(6))
		if w-gutter >= 40 {
			contentW = w - gutter
		}
	}
	cgtx := gtx
	cgtx.Constraints = layout.Constraints{
		Min: image.Point{},
		Max: image.Pt(contentW, 1<<20),
	}
	prevViewActive := u.renderViewportActive
	prevViewOff := u.renderViewportOff
	prevViewH := u.renderViewportH
	prevOrigin := u.layoutOriginY
	// While content is recorded for measuring, cull against the current viewport
	// plus the wheel target so a fast tick cannot reveal a blank strip before
	// the easing catches up.
	viewOff := int(math.Round(float64(st.offset)))
	viewH := h
	targetOff := int(math.Round(float64(st.target)))
	if targetOff < viewOff {
		if viewOff > 0 {
			viewH += viewOff - targetOff
		}
		viewOff = targetOff
	} else if targetOff > viewOff {
		viewH += targetOff - viewOff
	}
	if viewOff < 0 {
		viewOff = 0
	}
	u.renderViewportActive = true
	u.renderViewportOff = viewOff
	u.renderViewportH = viewH
	u.layoutOriginY = 0
	contentH := measure(cgtx, h)
	u.renderViewportActive = prevViewActive
	u.renderViewportOff = prevViewOff
	u.renderViewportH = prevViewH
	u.layoutOriginY = prevOrigin
	if contentH < h {
		contentH = h
	}
	st.contentH = contentH
	st.viewportH = h
	maxOff := float32(contentH - h)
	if maxOff < 0 {
		maxOff = 0
	}
	if req, ok := u.scrollRequests[key]; ok {
		delete(u.scrollRequests, key)
		if !st.barDragging {
			st.target = req
		}
	}
	if st.target < 0 {
		st.target = 0
	} else if st.target > maxOff {
		st.target = maxOff
	}
	if st.barDragging {
		st.offset = st.target
		st.lastStep = gtx.Now
	} else {
		// Time-based exponential easing: frame-rate independent and gentler
		// than the old fixed 30%/frame step, so wheel/trackpad scrolling glides.
		dt := float32(0)
		if !st.lastStep.IsZero() {
			dt = float32(gtx.Now.Sub(st.lastStep).Seconds())
		}
		if dt <= 0 || dt > 0.05 {
			dt = 1.0 / 60.0
		}
		st.lastStep = gtx.Now
		diff := st.target - st.offset
		if diff > -0.15 && diff < 0.15 {
			st.offset = st.target
		} else {
			const tau = float32(0.07)
			alpha := 1 - float32(math.Exp(-float64(dt/tau)))
			st.offset += diff * alpha
		}
	}
	if st.offset < 0 {
		st.offset = 0
	} else if st.offset > maxOff {
		st.offset = maxOff
	}
	off := int(math.Round(float64(st.offset)))
	// clip + scroll handler + content
	viewport := image.Rect(0, 0, w, h)
	area := clip.Rect(viewport).Push(gtx.Ops)
	st.scroll.Add(gtx.Ops)
	trans := op.Offset(image.Pt(0, -off)).Push(gtx.Ops)
	dgtx := gtx
	dgtx.Constraints = layout.Constraints{
		Min: image.Point{},
		Max: image.Pt(contentW, 1<<20),
	}
	prevViewActive = u.renderViewportActive
	prevViewOff = u.renderViewportOff
	prevViewH = u.renderViewportH
	prevOrigin = u.layoutOriginY
	u.renderViewportActive = true
	u.renderViewportOff = off
	u.renderViewportH = h
	u.layoutOriginY = 0
	draw(dgtx, off, contentW, h)
	u.renderViewportActive = prevViewActive
	u.renderViewportOff = prevViewOff
	u.renderViewportH = prevViewH
	u.layoutOriginY = prevOrigin
	trans.Pop()
	area.Pop()
	// scrollbar (lyrics are driven automatically and stay free of a visible bar)
	if !hideBar && contentH > h && maxOff > 0 {
		thumbH := maxInt(18, int(float32(h)*float32(h)/float32(contentH)))
		if thumbH > h {
			thumbH = h
		}
		thumbY := int(st.offset / maxOff * float32(h-thumbH))
		barHover := u.stepHover(&st.barHoverAmt, st.barHovered || st.barDragging)
		thumb := image.Rect(w-barW-2, thumbY, w-2, thumbY+thumbH)
		if barHover > 0.001 {
			fillRRect(gtx, thumb, barW/2, surfaceA(lerpByte(0, 0x90, barHover)))
		}
		barArea := clip.Rect(image.Rect(w-barW-4, 0, w, h)).Push(gtx.Ops)
		event.Op(gtx.Ops, st)
		barArea.Pop()
	}
	if st.target != st.offset || st.scroll.State() == gesture.StateFlinging {
		gtx.Execute(op.InvalidateCmd{})
	}
	return layout.Dimensions{Size: image.Pt(w, h)}
}

func (s *scrollState) setBarOffset(thumbY float32, thumbH int, maxOff int) {
	track := s.viewportH - thumbH
	if track <= 0 {
		return
	}
	if thumbY < 0 {
		thumbY = 0
	} else if thumbY > float32(track) {
		thumbY = float32(track)
	}
	off := thumbY / float32(track) * float32(maxOff)
	s.offset = off
	s.target = off
}

// --- Pager ---

func (u *UI) pager(gtx layout.Context, key string, page, totalPages int, th uiTheme, onGo func(int)) layout.Dimensions {
	if totalPages < 1 {
		totalPages = 1
	}
	if page < 1 {
		page = 1
	} else if page > totalPages {
		page = totalPages
	}
	W, H := 34, 34
	move := func(next int) {
		if next < 1 {
			next = 1
		}
		if next > totalPages {
			next = totalPages
		}
		if onGo != nil && next != page {
			onGo(next)
		}
	}
	prevSpec := buttonSpec{Icon: "chevron-left", IconSize: 15, W: W, H: H, Flat: true, Disabled: page <= 1}
	nextSpec := buttonSpec{Icon: "chevron-right", IconSize: 15, W: W, H: H, Flat: true, Disabled: page >= totalPages}
	// page editor
	entryKey := key + ":entry"
	st := u.editorState(entryKey)
	if !st.initialized {
		st.initialized = true
		st.ed.SingleLine = true
		st.ed.Submit = true
		st.ed.Alignment = text.Middle
		st.ed.SetText(strconv.Itoa(page))
	}
	// handle focus clearing behavior
	focused := gtx.Focused(&st.ed)
	if focused && !st.wasFocused {
		st.ed.SetText("")
	}
	if !focused && st.wasFocused {
		if strings.TrimSpace(st.ed.Text()) == "" {
			st.ed.SetText(strconv.Itoa(page))
		}
	}
	for {
		ev, ok := st.ed.Update(gtx)
		if !ok {
			break
		}
		u.invalidateOnce = true
		if _, ok := ev.(widget.SubmitEvent); ok {
			parsed, err := strconv.Atoi(strings.TrimSpace(st.ed.Text()))
			if err != nil {
				st.ed.SetText(strconv.Itoa(page))
			} else {
				move(parsed)
				st.ed.SetText(strconv.Itoa(page))
			}
			gtx.Execute(giokey.FocusCmd{})
		}
	}
	// if page changed externally while unfocused, update text
	if !focused && !st.wasFocused && strings.TrimSpace(st.ed.Text()) != strconv.Itoa(page) {
		st.ed.SetText(strconv.Itoa(page))
	}
	// layout
	rowH := H
	pad := 6
	totalW := W + pad + 52 + pad + 46 + pad + W
	trans := op.Offset(image.Pt(0, 0)).Push(gtx.Ops)
	defer trans.Pop()
	x := 0
	gtxPrev := gtx
	gtxPrev.Constraints = layout.Exact(image.Pt(W, H))
	tx := op.Offset(image.Pt(x, 0)).Push(gtx.Ops)
	u.button(gtxPrev, key+":prev", prevSpec, th, func() { move(page - 1) })
	tx.Pop()
	x += W + pad
	// entry box
	er := image.Rect(x, 0, x+52, H)
	gradientRRect(gtx, er, 9, color.NRGBA{R: 0x18, G: 0x17, B: 0x1D, A: 0xE0}, color.NRGBA{R: 0x10, G: 0x0F, B: 0x14, A: 0xE8})
	strokeRRect(gtx, image.Rect(er.Min.X, er.Min.Y, er.Max.X-1, er.Max.Y-1), 9, 1, colGlassEdge)
	// hint placeholder when focused empty: current page
	hint := ""
	if st.ed.Len() == 0 {
		hint = strconv.Itoa(page)
	}
	if hint != "" {
		u.drawTextAt(gtx, x+18, (H-gtx.Sp(13))/2, hint, textOptions{size: 13, color: colFaint})
	}
	textMat := op.Record(gtx.Ops)
	paint.ColorOp{Color: colText}.Add(gtx.Ops)
	tm := textMat.Stop()
	selMat := op.Record(gtx.Ops)
	paint.ColorOp{Color: withAlpha(th.accent, 0x66)}.Add(gtx.Ops)
	sm := selMat.Stop()
	eclip := clip.Rect(image.Rect(x+4, 2, x+48, H-2)).Push(gtx.Ops)
	etrans := op.Offset(image.Pt(x+4, (H-gtx.Sp(13))/2)).Push(gtx.Ops)
	egtx := gtx
	lineH := gtx.Sp(13) + gtx.Dp(unit.Dp(6))
	egtx.Constraints = layout.Constraints{Min: image.Pt(44, lineH), Max: image.Pt(44, lineH)}
	st.ed.Layout(egtx, u.shaper, textFont(false), 13, tm, sm)
	etrans.Pop()
	eclip.Pop()
	st.wasFocused = focused
	x += 52 + pad
	// "/ N" count
	countText := "/ " + strconv.Itoa(totalPages)
	u.drawTextAt(gtx, x, (H-gtx.Sp(12))/2, countText, textOptions{size: 12, color: colMuted})
	x += 46 + pad
	tx2 := op.Offset(image.Pt(x, 0)).Push(gtx.Ops)
	nextGtx := gtx
	nextGtx.Constraints = layout.Exact(image.Pt(W, H))
	u.button(nextGtx, key+":next", nextSpec, th, func() { move(page + 1) })
	tx2.Pop()
	_ = totalW
	_ = rowH
	return layout.Dimensions{Size: image.Pt(totalW, H)}
}

// helper to keep imports used
var (
	_ = time.Now
	_ = transformIdentity
)

func transformIdentity() f32.Affine2D { return f32.AffineId() }

// --- Text-in-rect helpers ---

func (u *UI) drawTextRect(gtx layout.Context, r image.Rectangle, txt string, opt textOptions) layout.Dimensions {
	if r.Dx() <= 0 || r.Dy() <= 0 {
		return layout.Dimensions{}
	}
	inner := gtx
	inner.Constraints = layout.Constraints{Min: image.Point{}, Max: r.Size()}
	if opt.align == text.Middle || opt.align == text.End {
		inner.Constraints.Min.X = r.Dx()
	}
	tr := op.Offset(r.Min).Push(gtx.Ops)
	d := u.drawText(inner, txt, opt)
	tr.Pop()
	return d
}

func (u *UI) drawTextRow(gtx layout.Context, r image.Rectangle, txt string, opt textOptions) layout.Dimensions {
	if opt.maxLines == 0 {
		opt.maxLines = 1
	}
	if !opt.truncate {
		opt.truncate = true
	}
	if opt.size == 0 {
		opt.size = 14
	}
	y := r.Min.Y + (r.Dy()-int(float64(gtx.Sp(opt.size))*1.35))/2
	rr := image.Rect(r.Min.X, y, r.Max.X, r.Max.Y)
	return u.drawTextRect(gtx, rr, txt, opt)
}

func (u *UI) drawTextCentered(gtx layout.Context, r image.Rectangle, txt string, opt textOptions) layout.Dimensions {
	if opt.size == 0 {
		opt.size = 14
	}
	inner := gtx
	inner.Constraints = layout.Constraints{Min: image.Pt(r.Dx(), 0), Max: r.Size()}
	tr := op.Offset(r.Min).Push(gtx.Ops)
	d := u.drawText(inner, txt, opt)
	tr.Pop()
	return d
}
