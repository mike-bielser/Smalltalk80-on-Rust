"Mac-style scroll bars for the Smalltalk-80 V2 image: inside each scrolling
pane, on its right edge, shown as the Mac's System Settings say.

The original ScrollController draws its scroll bar only while its pane is
active, 32 pixels wide and to the left of the pane, on top of whatever is
there, and puts the saved pixels back when the pane becomes inactive. With
this file, every pane whose controller is a ScrollController (text, code,
lists) keeps a strip of ScrollBarWidth pixels on its right for a scroll
bar, drawn whenever the pane is drawn:

- a white track with a black thumb with rounded corners; the thumb's
  size and position show how much of the contents is visible and where;
- drag the thumb to scroll; press above or below it to page up or down,
  repeating while the button is held;
- the cursor stays the normal arrow over the bar;
- the scroll wheel and trackpad scroll the pane under the cursor in the
  active window, in whole lines;
- the Mac's Appearance settings are followed (class HostSettings): with
  Show scroll bars set to Always the thumb is always drawn; otherwise
  (When scrolling, or Automatic, taken as a trackpad) only the empty track
  shows until the wheel or trackpad scrolls or the cursor is on the bar,
  and Click in the scroll bar to Jump to the spot that's clicked moves
  the thumb there and lets it be dragged, instead of paging.

How: View>>computeInsetDisplayBox leaves the strip out of the pane, so text
and lists lay themselves out in the narrower box; the displayView methods
of ListView, TextView and StringHolderView draw the bar after the
contents; ScrollController computes the bar from the view instead of
keeping it only while active.

The wheel needs primitive 169, which answers the scroll movement since it
was last called, in pixels. Without it (an older VM, or headless) the
wheel does nothing and everything else works. Primitive 169 is not used by
the Xerox image. The settings need primitive 177; without it the image
keeps the values it last got, or uses the Mac's defaults.

Open windows are laid out again at the end of this file."!

Object subclass: #HostSettings
	instanceVariableNames: ''
	classVariableNames: 'Values '
	poolDictionaries: ''
	category: 'System-Host'!

!HostSettings class methodsFor: 'accessing'!
at: aName default: aString
	"Answer the host's setting aName, a String, as the host read it from its
	preferences when it started (primitive 177). The image keeps the last
	value it got: without primitive 177 (an older VM) or settings (not a
	Mac) it answers that, or else aString."

	| value |
	Values == nil ifTrue: [Values _ Dictionary new].
	(self primHostSetting: 'HostSettings') == nil ifTrue:
		[^Values at: aName ifAbsent: [aString]].
	value _ self primHostSetting: aName.
	value == nil ifTrue: [value _ aString].
	Values at: aName put: value.
	^value!
showsScrollBarsAlways
	"Answer whether scroll bars always show their thumb: System Settings,
	Appearance, Show scroll bars: Always. When scrolling and Automatic
	(taken as a trackpad) show it only while scrolling."

	^(self at: 'AppleShowScrollBars' default: 'Automatic') = 'Always'!
jumpsToClickedSpot
	"Answer whether a click in a scroll bar moves the thumb there: System
	Settings, Appearance, Click in the scroll bar to: Jump to the spot
	that's clicked. Otherwise it pages."

	^(self at: 'AppleScrollerPagingBehavior' default: '0') = '1'! !

!HostSettings class methodsFor: 'private'!
primHostSetting: aString
	"Answer the value of the host setting named aString, or nil."

	<primitive: 177>
	^nil! !

Object subclass: #HostScrolling
	instanceVariableNames: ''
	classVariableNames: 'LastWheel Rest Shown '
	poolDictionaries: ''
	category: 'System-Host'!

!HostScrolling class methodsFor: 'accessing'!
takeLines: lineHeight
	"Answer how far the wheel and trackpad moved since the last call, in
	whole lines of lineHeight pixels, as pixels: positive to show what is
	above. What is less than a line is kept for the next call."

	| delta total amount |
	delta _ self primScrollDelta.
	delta isNil ifTrue: [^0].
	total _ (Rest isNil ifTrue: [0] ifFalse: [Rest]) + delta.
	amount _ total abs // lineHeight * lineHeight * total sign.
	Rest _ total - amount.
	^amount! !

!HostScrolling class methodsFor: 'showing the thumb'!
shown
	"Answer the scroll controller whose thumb shows while scrolling (when
	scroll bars do not always show it), or nil."

	^Shown!
shown: aScrollController
	Shown _ aScrollController!
wheelMoved
	"Note that the wheel or trackpad just scrolled."

	LastWheel _ Time millisecondClockValue!
wheelMovedRecently
	"Answer whether the wheel or trackpad scrolled in the last 800
	milliseconds."

	| now |
	LastWheel == nil ifTrue: [^false].
	now _ Time millisecondClockValue.
	now < LastWheel ifTrue: [^false].
	^now - LastWheel < 800! !

!HostScrolling class methodsFor: 'private'!
primScrollDelta
	"Answer the scroll wheel and trackpad movement since the last call, in
	pixels, positive to show what is above, or nil if this VM does not
	offer it."

	<primitive: 169>
	^nil! !

!ScrollController class methodsFor: 'scroll bar'!
scrollBarWidth
	"Answer the width in pixels of the strip each scrolling pane keeps on its
	right for its scroll bar, including the bar's right border."

	^12! !

!View methodsFor: 'scroll bar'!
scrollBarWidth
	"Answer the width of the scroll bar strip this view keeps on its right:
	that of a ScrollController if the view has one or will get one by
	default, otherwise 0. (smalltalk/HostScrolling.st)"

	| controllerClass |
	controllerClass _ controller == nil
		ifTrue: [self defaultControllerClass]
		ifFalse: [controller class].
	(controllerClass inheritsFrom: ScrollController) ifFalse: [^0].
	^ScrollController scrollBarWidth!
displayScrollBar
	"Draw the scroll bar in the strip on the right, if this view has one.
	(smalltalk/HostScrolling.st)"

	self scrollBarWidth > 0 ifFalse: [^self].
	(self controller isKindOf: ScrollController)
		ifTrue: [controller displayScrollBar]! !

!View methodsFor: 'private'!
computeInsetDisplayBox
	"Compute the View's inset display box by intersecting the superView's inset
	display box with the View's window transformed to display coordinates and
	then inseting the result by the border width. It is sent by
	View|insetDisplayBox if the inset display box is nil.
	(smalltalk/HostScrolling.st leaves out the strip on the right where the
	scroll bar of a scrolling view goes; see View>>scrollBarWidth.)"

	| box |
	self isTopView
		ifTrue:
			[box _ (self displayTransform: self getWindow) insetBy: borderWidth]
		ifFalse:
			[box _ (superView insetDisplayBox
				intersect: (self displayTransform: self getWindow))
						insetBy: borderWidth].
	^box origin corner: (box corner - (self scrollBarWidth @ 0))! !

!ListView methodsFor: 'displaying'!
displayView
	"(smalltalk/HostScrolling.st adds the scroll bar.)"

	self clearInside.
	list displayOn: Display.
	self displaySelectionBox.
	self displayScrollBar! !

!TextView methodsFor: 'displaying'!
displayView
	"(smalltalk/HostScrolling.st adds the scroll bar.)"

	self clearInside.
	self controller display.
	self displayScrollBar! !

!StringHolderView methodsFor: 'displaying'!
displayView
	"(smalltalk/HostScrolling.st adds the scroll bar.)"

	self clearInside.
	(self controller isKindOf: ParagraphEditor)
		ifTrue: [controller display]
		ifFalse: [displayContents display].
	self displayScrollBar! !

!SelectionInListView methodsFor: 'displaying'!
displayView
	"(smalltalk/HostScrolling.st adds the scroll bar.)"

	isEmpty
		ifTrue: 
			[self clearInside.
			self displayScrollBar]
		ifFalse: [super displayView]!
displayScrollBar
	"An empty list gets the track without a thumb. (smalltalk/
	HostScrolling.st)"

	isEmpty ifFalse: [^super displayScrollBar].
	(self scrollBarWidth > 0 and: [self controller isKindOf: ScrollController])
		ifTrue: [controller displayScrollBarTrack]! !

!ScrollController methodsFor: 'initialize-release'!
initialize
	"(smalltalk/HostScrolling.st: the bar has a border on the right, top
	and bottom only, since the pane's own border is its left edge, and the
	thumb is black.)"

	super initialize.
	scrollBar _ Quadrangle new.
	scrollBar borderWidthLeft: 0 right: 1 top: 1 bottom: 1.
	scrollBar insideColor: Form white.
	marker _ Quadrangle new.
	marker borderWidth: 0.
	marker insideColor: Form black! !

!ScrollController methodsFor: 'basic control sequence'!
controlInitialize
	"The bar is part of the pane now and is already on the screen; draw it
	again in case the contents changed since (through the view, which
	knows whether there is anything to scroll). (smalltalk/HostScrolling.st;
	the original drew the bar here, outside the pane, and saved the screen
	under it.)"

	super controlInitialize.
	view displayScrollBar!
controlTerminate
	"Leave the bar on the screen. (smalltalk/HostScrolling.st; the original
	put back the screen it had saved under the bar.)"

	super controlTerminate.
	self hideThumb.
	savedArea _ nil! !

!ScrollController methodsFor: 'basic control sequence'!
controlLoop
	"Scroll with the wheel or trackpad, too. (smalltalk/HostScrolling.st)"

	[self isControlActive]
		whileTrue: 
			[Processor yield.
			self scrollByWheel.
			self showOrHideThumb.
			self controlActivity]! !

!ScrollController methodsFor: 'control defaults'!
isControlWanted
	"Take control when the cursor is in the pane or on its scroll bar.
	(smalltalk/HostScrolling.st adds the scroll bar, which is outside the
	pane's inset display box.)"

	^self viewHasCursor | self scrollBarContainsCursor! !

!ScrollController methodsFor: 'scroll bar'!
scrollBarFrame
	"Answer the rectangle of the scroll bar: the strip on the right of the
	view, from the top to the bottom of its display box."

	| box |
	box _ view displayBox.
	^box topRight extent: (ScrollController scrollBarWidth @ box height)!
displayScrollBarTrack
	"Draw the scroll bar without its thumb."

	scrollBar region: self scrollBarFrame.
	scrollBar displayOn: Display!
displayScrollBar
	"Draw the scroll bar and its thumb from the view's current contents and
	position."

	self displayScrollBarTrack.
	self showsThumb ifFalse: [^self].
	marker region: (self thumbRegion: self computeMarkerRegion).
	marker _ marker align: marker topCenter with: scrollBar inside topCenter.
	self moveMarker!
thumbRegion: aRectangle
	"Answer a marker region of the thumb's width, and at least a little
	taller than wide, from aRectangle as computed by computeMarkerRegion."

	| width height |
	width _ scrollBar inside width - 6 max: 1.
	height _ (aRectangle height max: width + 4) min: scrollBar inside height.
	^0 @ 0 extent: width @ height!
showsThumb
	"Answer whether the thumb is drawn: always, or while this controller
	scrolls, as the host's settings say."

	^HostSettings showsScrollBarsAlways or: [HostScrolling shown == self]!
showOrHideThumb
	"When scroll bars show only while scrolling: show the thumb while the
	wheel or trackpad scrolls or the cursor is on the bar, otherwise only
	the empty track."

	HostSettings showsScrollBarsAlways ifTrue: [^self].
	(self scrollBarContainsCursor or: [HostScrolling wheelMovedRecently])
		ifTrue: [self showThumb]
		ifFalse: [self hideThumb]!
showThumb
	HostScrolling shown == self ifTrue: [^self].
	HostScrolling shown: self.
	self displayScrollBar!
hideThumb
	HostScrolling shown == self ifFalse: [^self].
	HostScrolling shown: nil.
	HostSettings showsScrollBarsAlways ifFalse: [self displayScrollBarTrack]!
pageAmount
	"Answer how far one page up or down moves the contents: the height of
	the view less one line, in whole lines."

	| grid |
	grid _ self scrollGrid.
	^(view insetDisplayBox height - grid max: grid) truncateTo: grid!
scrollGrid
	"Answer the height of one line of the contents."

	^16! !

!ParagraphEditor methodsFor: 'scroll bar'!
scrollGrid
	^paragraph lineGrid! !

!ParagraphEditor methodsFor: 'scrolling'!
scrollBy: heightToMove 
	"Move the paragraph by the amount, heightToMove, and reset the text selection.
	(smalltalk/HostScrolling.st draws the scroll bar again, since the bar
	now stays on the screen: typing past the bottom scrolls, too.)"
	self deselect.
	paragraph scrollBy: heightToMove.
	startBlock _ paragraph characterBlockForIndex: startBlock stringIndex.
	stopBlock _ paragraph characterBlockForIndex: stopBlock stringIndex.
	self select.
	view displayScrollBar! !

!ListController methodsFor: 'scroll bar'!
scrollGrid
	^view list lineGrid! !

!ScrollController methodsFor: 'scrolling'!
scroll
	"Act on the scroll bar while the cursor is on it: drag the thumb, or
	page up or down when the button goes down above or below it.
	(smalltalk/HostScrolling.st; the original scrolled by how far the
	cursor was from the top of the bar, up or down by which third of the
	bar's width it was in.)"

	| savedCursor |
	savedCursor _ sensor currentCursor.
	self changeCursor: Cursor normal.
	[self scrollBarContainsCursor]
		whileTrue:
			[Processor yield.
			sensor redButtonPressed
				ifTrue:
					[(self markerContainsCursor)
						ifTrue: [self dragThumb]
						ifFalse:
							[HostSettings jumpsToClickedSpot
								ifTrue: [self jumpToCursor. self dragThumb]
								ifFalse: [self pageWhilePressed]]]].
	savedCursor show!
dragThumb
	"Move the thumb with the cursor while the red button is down, and
	scroll the contents along with it."

	| offset |
	offset _ sensor cursorPoint y - marker top.
	[sensor redButtonPressed]
		whileTrue:
			[(sensor cursorPoint y - offset) ~= marker top
				ifTrue:
					[self moveMarker: sensor cursorPoint y - offset - marker top.
					self canScroll ifTrue: [self scrollView]].
			Processor yield].
	self moveMarker!
scrollByWheel
	"Scroll by the wheel and trackpad movement since the last look."

	| amount |
	amount _ HostScrolling takeLines: self scrollGrid.
	(amount ~= 0 and: [self canScroll])
		ifTrue: 
			[HostScrolling wheelMoved.
			self showOrHideThumb.
			self scrollView: amount.
			self moveMarker]!
jumpToCursor
	"Move the thumb so its middle is at the cursor, and scroll the
	contents to match: Jump to the spot that's clicked."

	self moveMarker: sensor cursorPoint y - marker center y.
	self canScroll ifTrue: [self scrollView]!
pageWhilePressed
	"Page up or down, towards the cursor, while the red button is down and
	the cursor is still above or below the thumb."

	| up first |
	up _ sensor cursorPoint y < marker top.
	first _ true.
	[sensor redButtonPressed
		and: [self scrollBarContainsCursor
		and: [(self markerContainsCursor) not
		and: [up = (sensor cursorPoint y < marker top)]]]]
		whileTrue:
			[self canScroll ifTrue:
				[self scrollView: (up ifTrue: [self pageAmount] ifFalse: [self pageAmount negated]).
				self moveMarker].
			(Delay forMilliseconds: (first ifTrue: [400] ifFalse: [100])) wait.
			first _ false].
	sensor waitNoButton! !

!ScrollController methodsFor: 'cursor'!
markerContainsCursor
	"Answer whether the thumb contains the cursor."

	^marker containsPoint: sensor cursorPoint!
scrollBarContainsCursor
	"Answer whether the cursor is anywhere within the scroll bar area.
	(smalltalk/HostScrolling.st computes the bar from the view, so this
	works while the pane is not active too.)"

	^self scrollBarFrame containsPoint: sensor cursorPoint! !

!ScrollController methodsFor: 'marker adjustment'!
markerRegion: aRectangle
	"Set the area defined by aRectangle as the marker.  Fill it with gray tone.
	(smalltalk/HostScrolling.st gives it the thumb's width, and draws
	nothing while the thumb is hidden.)"

	self showsThumb ifFalse: [^self].
	Display fill: marker mask: scrollBar insideColor.
	marker region: (self thumbRegion: aRectangle).
	marker _ marker align: marker topCenter with: scrollBar inside topCenter!
moveMarker: anInteger
	"Update the marker so that is is translated by an amount corresponding to
	a distance of anInteger, constrained within the boundaries of the scroll bar.
	(smalltalk/HostScrolling.st rounds the thumb's corners, and draws
	nothing while the thumb is hidden.)"

	self showsThumb ifFalse: [^self].
	Display fill: marker mask: scrollBar insideColor.
	marker _ marker translateBy: 0 @
				((anInteger min: scrollBar inside bottom - marker bottom) max:
					scrollBar inside top - marker top).
	marker displayOn: Display.
	(Array
		with: marker topLeft
		with: marker topRight - (1 @ 0)
		with: marker bottomLeft - (0 @ 1)
		with: marker bottomRight - (1 @ 1))
		do: [:corner | Display fill: (corner extent: 1 @ 1) mask: scrollBar insideColor]! !

"Give existing scroll controllers the new bar and thumb, and lay out and
draw every open window again with the strip for the bar."
ScrollController allSubInstancesDo:
	[:c |
	c instVarAt: (ScrollController allInstVarNames indexOf: 'scrollBar')
		put: ((Quadrangle new)
			borderWidthLeft: 0 right: 1 top: 1 bottom: 1;
			insideColor: Form white;
			yourself).
	c instVarAt: (ScrollController allInstVarNames indexOf: 'marker')
		put: ((Quadrangle new)
			borderWidth: 0;
			insideColor: Form black;
			yourself).
	c instVarAt: (ScrollController allInstVarNames indexOf: 'savedArea') put: nil].
ScheduledControllers scheduledControllers do: [:c | c view unlock].
ScheduledControllers restore.
Transcript show: 'Host scrolling ready.'; cr!
