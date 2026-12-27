"Host windows for the Smalltalk-80 V2 image: extra windows on the host's
screen, each showing one Form, with the host's own title bar, close
button, moving, resizing and full screen. Step W3/W4 of
docs/design/native-windows.md; the existing browsers and workspaces stay in
the display window for now.

A HostWindow shows its form; draw on the form as on any other (copyBits
into it shows on the screen by itself). Events arrive in the window's
handleEvent:with:with:with:, called from one process for all windows:
close requested, resized, mouse moved, button down and up, key typed,
focus. The defaults close the window when asked, and on resizing give it a
new form of the new size with the old picture copied in. Subclasses draw
and react; HostScribbleWindow is an example:

	HostScribbleWindow open

Primitives 170-175, unused by the Xerox image: open a window on a form
with a title, close it, set its title, give it another form, read the next
event, and register the semaphore signalled once for each event. Without
them (an older VM, or headless) opening a window fails with an error.

Host windows are not saved in a snapshot: after a restart the image no
longer has them. Evaluate HostWindow reset before opening new ones."!

Object subclass: #HostWindow
	instanceVariableNames: 'id form title '
	classVariableNames: 'EventProcess EventSemaphore Windows '
	poolDictionaries: ''
	category: 'System-Host'!

!HostWindow class methodsFor: 'instance creation'!
on: aForm title: aString
	"Open a host window showing aForm, titled aString."

	^self new setForm: aForm title: aString! !

!HostWindow class methodsFor: 'events'!
startEvents
	"Start the process that hands the windows their events, unless it
	runs."

	EventProcess == nil ifFalse: [^self].
	Windows == nil ifTrue: [Windows _ Dictionary new].
	EventSemaphore _ Semaphore new.
	self primWindowSemaphore: EventSemaphore.
	EventProcess _ [self runEvents] newProcess.
	EventProcess priority: Processor userSchedulingPriority.
	EventProcess resume!
runEvents
	"Wait for events and hand each to its window."

	| event window |
	event _ Array new: 5.
	[true]
		whileTrue:
			[EventSemaphore wait.
			[(self primNextWindowEvent: event) == true]
				whileTrue:
					[window _ Windows at: (event at: 1) ifAbsent: [nil].
					window == nil ifFalse:
						[window
							handleEvent: (event at: 2)
							with: (event at: 3)
							with: (event at: 4)
							with: (event at: 5)]]]!
reset
	"Forget all host windows and stop the event process: after a restart,
	which closes them, or to start again."

	EventProcess == nil ifFalse: [EventProcess terminate].
	EventProcess _ nil.
	Windows == nil ifFalse:
		[Windows do: [:w | self primCloseWindow: w id]].
	Windows _ Dictionary new.
	self primWindowSemaphore: nil! !

!HostWindow class methodsFor: 'private'!
register: aHostWindow
	Windows == nil ifTrue: [Windows _ Dictionary new].
	Windows at: aHostWindow id put: aHostWindow.
	self startEvents!
unregister: aHostWindow
	Windows == nil ifFalse: [Windows removeKey: aHostWindow id ifAbsent: []]! !

!HostWindow class methodsFor: 'primitives'!
primOpenWindow: aForm title: aString
	"Open a host window showing aForm. Answer its number, or nil if this VM
	has no host windows or cannot open another."

	<primitive: 170>
	^nil!
primCloseWindow: anInteger
	<primitive: 171>
	^nil!
primWindow: anInteger title: aString
	<primitive: 172>
	^nil!
primWindow: anInteger form: aForm
	<primitive: 173>
	^nil!
primNextWindowEvent: anArray
	"Fill anArray with the next event: window number, kind, and three
	values. Answer true, or false if no event waits."

	<primitive: 174>
	^false!
primWindowSemaphore: aSemaphore
	<primitive: 175>
	^nil! !

!HostWindow methodsFor: 'accessing'!
id
	^id!
form
	^form!
form: aForm
	"Show aForm instead of the current form."

	form _ aForm.
	HostWindow primWindow: id form: aForm!
title
	^title!
title: aString
	title _ aString.
	HostWindow primWindow: id title: aString! !

!HostWindow methodsFor: 'opening and closing'!
close
	"Close the window."

	HostWindow primCloseWindow: id.
	HostWindow unregister: self! !

!HostWindow methodsFor: 'events'!
handleEvent: kind with: a with: b with: c
	"Hand one event to the method for its kind."

	kind = 1 ifTrue: [^self closeRequested].
	kind = 2 ifTrue: [^self resizedTo: a @ b].
	kind = 3 ifTrue: [^self mouseMovedTo: a @ b].
	kind = 4 ifTrue: [^self button: a downAt: b @ c].
	kind = 5 ifTrue: [^self button: a upAt: b @ c].
	kind = 6 ifTrue: [^self keyTyped: (Character value: a)].
	kind = 7 ifTrue: [^self activated: a = 1]!
closeRequested
	"The user clicked the close button."

	self close!
resizedTo: extent
	"The window's inside is now extent pixels: show a form that size, with
	the old picture in its top left corner."

	| newForm |
	newForm _ Form extent: extent.
	newForm fill: newForm boundingBox mask: Form white.
	form displayOn: newForm at: 0 @ 0.
	self form: newForm.
	self drawFrame!
mouseMovedTo: aPoint!
button: anInteger downAt: aPoint!
button: anInteger upAt: aPoint!
keyTyped: aCharacter!
activated: aBoolean!
drawFrame
	"Draw whatever goes around the contents after a resize."! !

!HostWindow methodsFor: 'private'!
setForm: aForm title: aString
	id _ HostWindow primOpenWindow: aForm title: aString.
	id == nil ifTrue: [^self error: 'This VM has no host windows, or no more'].
	form _ aForm.
	title _ aString.
	HostWindow register: self! !

HostWindow subclass: #HostScribbleWindow
	instanceVariableNames: 'pen down last textAt '
	classVariableNames: ''
	poolDictionaries: ''
	category: 'System-Host'!

!HostScribbleWindow class methodsFor: 'examples'!
open
	"Open a window to draw in with the mouse (red button) and type in;
	the yellow button clears it.
	HostScribbleWindow open"

	| f |
	f _ Form extent: 320 @ 200.
	f fill: f boundingBox mask: Form white.
	^(self on: f title: 'Scribble') start! !

!HostScribbleWindow methodsFor: 'drawing'!
start
	down _ false.
	self clear!
clear
	form fill: form boundingBox mask: Form white.
	'Draw with the mouse, type, resize me' asDisplayText
		displayOn: form at: 8 @ 8.
	textAt _ 8 @ 30!
pen
	"A BitBlt that draws 2-pixel lines on the form."

	^BitBlt
		destForm: form
		sourceForm: (Form dotOfSize: 2)
		halftoneForm: Form black
		combinationRule: Form paint
		destOrigin: 0 @ 0
		sourceOrigin: 0 @ 0
		extent: 2 @ 2
		clipRect: form boundingBox! !

!HostScribbleWindow methodsFor: 'events'!
button: anInteger downAt: aPoint
	anInteger = 2 ifTrue: [^self clear].
	anInteger = 1 ifTrue:
		[down _ true.
		last _ aPoint.
		self pen drawFrom: aPoint to: aPoint]!
button: anInteger upAt: aPoint
	anInteger = 1 ifTrue: [down _ false]!
mouseMovedTo: aPoint
	down == true ifTrue:
		[self pen drawFrom: last to: aPoint.
		last _ aPoint]!
keyTyped: aCharacter
	| text |
	aCharacter asciiValue = 13 ifTrue: [^textAt _ 8 @ (textAt y + 16)].
	aCharacter asciiValue = 8 ifTrue: [^self].
	text _ (String with: aCharacter) asDisplayText.
	text displayOn: form at: textAt.
	textAt _ textAt + (text boundingBox width @ 0)!
activated: aBoolean
	self title: (aBoolean ifTrue: ['Scribble (active)'] ifFalse: ['Scribble'])! !

Transcript show: 'Host windows ready.'; cr!
