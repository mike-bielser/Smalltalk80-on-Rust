"The host's menu bar instead of the gray screen, for the Smalltalk-80 V2
image: once the Smalltalk windows are host windows of their own
(smalltalk/HostWindowing.st), the screen menu's commands (workspace,
browser, file list, transcript, system workspace, restore display) move to
the Mac menu bar, saving moves to its Image menu, and the display window,
with its gray background, is hidden for good. Step W6 of
docs/design/native-windows.md. Needs smalltalk/HostWindows.st and
smalltalk/HostWindowing.st first, and primitives 177-182:

	HostMenuBar start	(hide the gray screen; the menu bar takes over)
	HostMenuBar stop	(show the gray screen and its menu again)

On a host without a menu bar (primitive 178 fails) the gray screen stays.

A menu choice comes as a window event of kind 8 for window 0, the
display window, and waits in HostViewWindow's queue until the scheduler
runs it, in the user interface process, with no controller running: as
the screen menu's commands ran in the screen controller.

Saving asks nothing: Save Image saves under the name the host gives as
its ImageName setting (primitive 177), the image file's name or the one
Save Image As chose in the host's save panel. Quit and Open Image ask
whether to save in the host's own alert; Close Image quits without asking.

The Edit menu sends key codes to the text being edited, as Command-C,
-X and -V do (smalltalk/HostClipboard.st): 127 cut, 10 paste and 2 copy,
and this file's own 3 undo, 4 redo, 5 delete, 6 select all, 14 find and
16 find next, which no key of the Alto keyboard map produces. Redo is a
second undo, since Smalltalk's undo swaps the text back and forth.

Questions (confirm:, such as the close button's 'Contents have not been
saved') are asked in a host alert (primitive 179) where the host has
one, as a sheet on the window that asks (primitive 182). Close requests
that come together (closing a tab group sends one per tab) close all
their windows or, when one window refuses, none. The System Transcript closes
without asking.

Pop-up menus (PopUpMenu startUp: and startUp:withHeading:, the yellow-
and blue-button menus among them) are the host's own where it has them
(primitive 180, step W7): shown at the mouse, as wide as their longest
item, and never cut off by a small window. Without them, or for a menu
the host cannot show, the Smalltalk menu stays.

Prompts (FillInTheBlank request:..., such as Find) ask in a host alert
with a text field (primitive 181) where the host has one: Cancel answers
an empty string, as accepting an empty answer did.

A host window has no blue-button (window) menu: its title bar, edges,
minimize and close buttons and the Window menu do what under, move,
frame, collapse and close did."!

Object subclass: #HostMenuBar
	instanceVariableNames: ''
	classVariableNames: 'CloseAt CloseLock Closing LastFind Messages On Prompting RefusedAt '
	poolDictionaries: ''
	category: 'System-Host'!

!HostMenuBar class methodsFor: 'starting and stopping'!
start
	"Hide the gray screen and take the commands from the host's menu bar.
	HostMenuBar start"

	HostViewWindow isOn ifFalse: [^self].
	Messages _ #(restoreDisplay openFileList openBrowser openWorkspace
		openTranscript openSystemWorkspace saveImage quitImage saveAndQuit).
	Prompting _ nil.
	self installEditKeys.
	On _ (self primMenuBar: true) == true!
installEditKeys
	"Map the Edit menu's key codes to characters of their own (the same
	numbers) and those to ParagraphEditor's methods for them."

	| codes selectors |
	codes _ #(3 4 5 6 14 16).
	selectors _ #(undoKey: undoKey: deleteKey: selectAllKey: findKey: findNextKey:).
	1 to: codes size do:
		[:i |
		(InputSensor classPool at: #DefaultKeyboardMap)
			at: (codes at: i) + 1 put: (Character value: (codes at: i)).
		(ParagraphEditor classPool at: #Keyboard)
			at: (codes at: i) + 1 put: (selectors at: i)]!
stop
	"Show the gray screen and its menu again.
	HostMenuBar stop"

	On == true ifFalse: [^self].
	On _ false.
	self primMenuBar: false!
isOn
	"Answer whether the host's menu bar stands for the gray screen."

	^On == true!
install
	"The image (re)started: hide the gray screen again."

	On == true ifTrue: [self primMenuBar: true]! !

!HostMenuBar class methodsFor: 'commands'!
chosen: anInteger
	"The user chose item anInteger of the host's menu bar: run it once the
	scheduler has no controller running."

	On == true ifFalse: [^self].
	(anInteger between: 1 and: Messages size) ifFalse: [^self].
	HostViewWindow pend: (Array with: #value with: [self run: (Messages at: anInteger)])!
run: aSymbol
	"Run the command aSymbol: one of the screen menu's, in the key window,
	or one of the Image menu's."

	HostViewWindow selectDisplayFor: HostViewWindow key.
	(#(saveImage quitImage saveAndQuit) includes: aSymbol)
		ifTrue: [^self perform: aSymbol].
	ScheduledControllers screenController perform: aSymbol!
imageName
	"Answer the name, without .im, the image is saved under."

	| prefix |
	prefix _ self primHostSetting: 'ImageName'.
	(prefix == nil or: [prefix isEmpty]) ifTrue: [^'snapshot'].
	^prefix!
saveImage
	"Save the image under its name, without asking."

	Smalltalk saveAs: self imageName thenQuit: false!
saveAndQuit
	Smalltalk saveAs: self imageName thenQuit: true!
quitImage
	Smalltalk quit! !

!HostMenuBar class methodsFor: 'editing'!
lastFind
	"Answer the text Find last looked for, or nil."

	^LastFind!
lastFind: aString
	LastFind _ aString! !

!HostMenuBar class methodsFor: 'questions'!
confirm: aString
	"Answer the user's yes (true) or no (false) to aString from a host
	alert, or nil if the host has none. The alert is a sheet on the
	window being worked in, which is asking."

	self primAskAbout: HostViewWindow numberShowingDisplay.
	^self primConfirm: aString! !

!HostMenuBar class methodsFor: 'closing windows'!
closeRequested: aHostViewWindow
	"Note a close request. Closing a tab group sends one for each tab,
	and they may come over a short while, some even while a question
	about an earlier one is showing: ignore those that come within a
	second of a refusal to close."

	| now |
	now _ Time millisecondClockValue.
	(RefusedAt notNil and: [(now - RefusedAt) abs < 1000]) ifTrue: [^self].
	self closeLock critical:
		[Closing == nil ifTrue: [Closing _ OrderedCollection new].
		(Closing includes: aHostViewWindow) ifFalse: [Closing addLast: aHostViewWindow].
		CloseAt _ now]!
runCloses
	"Once no close request has come for a moment, ask each window noted,
	the key window first, whether it may close (those with changed
	contents ask the user), and
	close them all if every one may, or none: as Close Window on a tab
	group does in other Mac applications."

	| windows now |
	(Closing == nil or: [Closing isEmpty]) ifTrue: [^self].
	now _ Time millisecondClockValue.
	(now - CloseAt) abs < 300 ifTrue: [^self].
	self closeLock critical:
		[windows _ Closing.
		Closing _ OrderedCollection new].
	"The window the user closed from asks first."
	windows _ (windows select: [:w | HostViewWindow isKey: w]) ,
		(windows reject: [:w | HostViewWindow isKey: w]).
	(windows detect: [:w | w mayClose not] ifNone: [nil]) == nil
		ifFalse: [^RefusedAt _ Time millisecondClockValue].
	windows do: [:w | w closeAsked]!
closesWaiting
	"Answer whether close requests wait to be run."

	^Closing notNil and: [Closing isEmpty not]!
closeLock
	CloseLock == nil ifTrue: [CloseLock _ Semaphore forMutualExclusion].
	^CloseLock! !

!HostMenuBar class methodsFor: 'menus'!
popUp: labelString lines: lineArray heading: aString
	"Show a pop-up menu of the host's own at the mouse, with the items in
	labelString, one per line, a line after each item numbered in
	lineArray (or nil), and aString (or nil) above them. Answer the number
	of the item chosen, 0 for none, or nil if the host has no such menus."

	| lines |
	labelString == nil ifTrue: [^nil].
	lines _ lineArray == nil ifTrue: [nil] ifFalse: [lineArray asArray].
	^self
		primPopUp: labelString asString
		lines: lines
		heading: (aString == nil ifTrue: [nil] ifFalse: [aString asString])! !

!HostMenuBar class methodsFor: 'questions'!
requestText: aString initialAnswer: anotherString
	"Answer the line of text the user typed in a host alert asking
	aString, with anotherString to start with: empty for Cancel, nil if
	the host has no such alerts."

	self primAskAbout: HostViewWindow numberShowingDisplay.
	^self
		primRequest: aString asString
		initialAnswer: (anotherString == nil ifTrue: [''] ifFalse: [anotherString asString])! !

!HostMenuBar class methodsFor: 'primitives'!
primMenuBar: aBoolean
	"Hide the display window and use the host's menu bar (aBoolean true),
	or show the display window again. Answer true, or nil if the host has
	no menu bar."

	<primitive: 178>
	^nil!
primHostSetting: aString
	"Answer the value of the host setting named aString, or nil."

	<primitive: 177>
	^nil!
primConfirm: aString
	"Ask aString in a host alert with yes and no. Answer true or false, or
	nil if the host has no alerts."

	<primitive: 179>
	^nil!
primPopUp: labelString lines: lineArray heading: aString
	"Show a host pop-up menu and answer the number of the item chosen, 0
	for none, or nil if the host has no pop-up menus."

	<primitive: 180>
	^nil!
primAskAbout: anInteger
	"Tell the host that the next question is about host window anInteger
	(or nil for none), so that it asks on that window."

	<primitive: 182>
	^nil!
primRequest: aString initialAnswer: anotherString
	"Ask aString in a host alert with a text field holding anotherString.
	Answer the text, empty for Cancel, or nil if the host has no such
	alerts."

	<primitive: 181>
	^nil! !

!FillInTheBlank class methodsFor: 'instance creation'!
request: messageString displayAt: aPoint centered: centered action: aBlock initialAnswer: aString useCRController: useCRController
	"Answer an instance of me whose question is messageString.  Once the user provides an answer, then evaluate aBlock. If centered, a Boolean, is false, display the view of the instance at aPoint; otherwise display it with its center at aPoint.
	(smalltalk/HostMenuBar.st: a host alert with a text field asks
	instead, where the host has one.)"

	| newBlank fillInView savedArea answer |
	answer _ HostMenuBar requestText: messageString initialAnswer: aString.
	answer == nil ifFalse: [^aBlock value: answer].
	newBlank _ self new initialize.
	newBlank action: aBlock.
	newBlank contents: aString.
	fillInView _ 
		FillInTheBlankView
			on: newBlank
			message: messageString
			displayAt: aPoint
			centered: centered
			useCRController: useCRController.
	savedArea _ Form fromDisplay: fillInView displayBox.
	fillInView display.
	fillInView controller centerCursorInView.
	fillInView controller startUp.
	fillInView release.
	savedArea displayOn: Display at: fillInView viewport topLeft! !

!PopUpMenu methodsFor: 'controlling'!
startUp: aSymbol 
	"Display and make a selection from the receiver as long as the button
	denoted by the symbol, aSymbol, is pressed.  Answer the current selection.
	(smalltalk/HostMenuBar.st: the host's own menu, where it has one.)"
	
	| index |
	index _ HostMenuBar popUp: labelString lines: lineArray heading: nil.
	index == nil ifFalse: [^selection _ index].
	self displayAt: Sensor cursorPoint 
		during: [Sensor cursorPoint: marker center.
				[self buttonPressed: aSymbol] whileFalse: [].
				[self buttonPressed: aSymbol] whileTrue: [self manageMarker]].
	^selection!
startUp: aSymbol withHeading: aText
	"Display and make a selection from the receiver as long as the button
	denoted by the symbol, aSymbol, is pressed.  Answer the current selection.
	(smalltalk/HostMenuBar.st: the host's own menu, where it has one.)"
	
	| index |
	index _ HostMenuBar popUp: labelString lines: lineArray heading: aText.
	index == nil ifFalse: [^selection _ index].
	self displayAt: Sensor cursorPoint withHeading: aText
		during: [Sensor cursorPoint: marker center.
				[self buttonPressed: aSymbol]
					whileFalse: [(frame containsPoint: Sensor cursorPoint) ifFalse: [Display flash: frame]].
				[self buttonPressed: aSymbol]
					whileTrue: [self manageMarker]].
	^selection! !

!ParagraphEditor methodsFor: 'sensor access'!
processKeyboard
	"Determine whether the user pressed the keyboard.  If so, read the keys.
	(smalltalk/HostMenuBar.st: Undo and Redo from the Edit menu, key codes
	3 and 4, are carried out first: readKeyboard starts a type-in, which
	replaces the text undo would put back.)"

	| code |
	sensor keyboardPressed ifFalse: [^self].
	code _ sensor keyboardPeek asciiValue.
	(code = 3 or: [code = 4])
		ifTrue:
			[sensor keyboard.
			^self undo].
	self readKeyboard! !

!ParagraphEditor methodsFor: 'editing'!
typeInFrom: characterStream
	"Put the characters typed just before, still waiting in
	characterStream, into the text first. (smalltalk/HostMenuBar.st)"

	sensor keyboard.
	characterStream isEmpty ifFalse:
		[self replaceSelectionWith:
			(Text string: characterStream contents emphasis: emphasisHere).
		startBlock _ stopBlock copy]!
undoKey: characterStream
	"Edit menu, Undo and Redo. (smalltalk/HostMenuBar.st)"

	self typeInFrom: characterStream.
	self undo.
	^true!
deleteKey: characterStream
	"Edit menu, Delete: remove the selection without copying it.
	(smalltalk/HostMenuBar.st)"

	self typeInFrom: characterStream.
	self deselect.
	self closeTypeIn.
	self replaceSelectionWith: Text new.
	self selectAndScroll.
	self updateMarker.
	^true!
selectAllKey: characterStream
	"Edit menu, Select All. (smalltalk/HostMenuBar.st)"

	self typeInFrom: characterStream.
	self deselect.
	self closeTypeIn.
	startBlock _ paragraph characterBlockForIndex: 1.
	stopBlock _ paragraph characterBlockForIndex: paragraph text size + 1.
	self select.
	^true!
findKey: characterStream
	"Edit menu, Find: ask for the text to find, then find it after the
	selection. The selected text, if any, is the answer to start with,
	else the text last looked for. (smalltalk/HostMenuBar.st)"

	| answer initial |
	self typeInFrom: characterStream.
	initial _ self selection asString.
	initial isEmpty ifTrue:
		[initial _ HostMenuBar lastFind == nil ifTrue: [''] ifFalse: [HostMenuBar lastFind]].
	answer _ FillInTheBlank
		request: 'Find:'
		initialAnswer: initial.
	answer isEmpty ifTrue: [^true].
	HostMenuBar lastFind: answer.
	self findNext.
	^true!
findNextKey: characterStream
	"Edit menu, Find Next: find the last text looked for after the
	selection; flash if it is not there. (smalltalk/HostMenuBar.st)"

	self typeInFrom: characterStream.
	self findNext.
	^true!
findNext
	"Select the next occurrence of the text Find last looked for after the
	selection; flash if there is none. (smalltalk/HostMenuBar.st)"

	| text |
	text _ HostMenuBar lastFind.
	(text == nil or: [text isEmpty]) ifTrue: [^self].
	self deselect.
	self closeTypeIn.
	(self findAndSelect: text) ifFalse: [self select. self flash]! !

!Object methodsFor: 'error handling'!
confirm: aString 
	"Create and start up a BinaryChoice menu with the argument as the message in order
	to determine true or false.  Answers true or false.
	(smalltalk/HostMenuBar.st: a host alert asks instead, where the host
	has one.)"
	| answer |
	answer _ HostMenuBar confirm: aString.
	answer == nil ifFalse: [^answer].
	answer _ false.
	BinaryChoice
		message: aString
		displayAt: Sensor cursorPoint
		centered: true
		ifTrue: [answer _ true]
		ifFalse: [answer _ false].
	^answer! !

!HostViewWindow class methodsFor: 'accessing'!
isKey: aHostViewWindow
	"Answer whether aHostViewWindow is the key window."

	^aHostViewWindow controller == Key!
numberShowingDisplay
	"Answer the number of the host window whose form is Display now (the
	window being worked in), or nil. (smalltalk/HostMenuBar.st)"

	Views do: [:w | w form == Display ifTrue: [^w id]].
	^nil! !

!HostViewWindow methodsFor: 'pending'!
closeNow
	"(smalltalk/HostMenuBar.st: the System Transcript closes without
	asking; it is no document. A window that refuses to close keeps the
	other close requests waiting from closing theirs.)"

	(ScheduledControllers scheduledControllers includes: controller) ifFalse: [^self].
	Smalltalk at: #Display put: form.
	controller model == Transcript ifFalse:
		[controller model changeRequest ifFalse: [^self]].
	controller closeAndUnschedule!
mayClose
	"Answer whether the window may close: ask, if its contents have
	changed. The System Transcript never asks. (smalltalk/HostMenuBar.st)"

	(ScheduledControllers scheduledControllers includes: controller) ifFalse: [^true].
	Smalltalk at: #Display put: form.
	controller model == Transcript ifTrue: [^true].
	^controller model changeRequest!
closeAsked
	"Close the window; mayClose has asked. (smalltalk/HostMenuBar.st)"

	(ScheduledControllers scheduledControllers includes: controller) ifFalse: [^self].
	controller closeAndUnschedule! !

!HostViewWindow methodsFor: 'events'!
closeRequested
	"The user clicked the close button, or chose Close Window or Close
	Tab. (smalltalk/HostMenuBar.st: HostMenuBar gathers the requests that
	come together, from closing a tab group, and closes them all or
	none.)"

	HostMenuBar closeRequested: self! !

!HostViewWindow class methodsFor: 'accessing'!
keepsControl: aController
	"Answer whether aController may go on running: its window is the key
	window and no close or resize waits. (smalltalk/HostMenuBar.st: nor
	a close request HostMenuBar gathers.)"

	On == true ifFalse: [^true].
	^Key == aController and: [Pending isEmpty and: [HostMenuBar closesWaiting not]]! !

!HostViewWindow class methodsFor: 'pending'!
runPending
	"Run the close requests and resizes that wait. Sent by the scheduler,
	when no controller runs. (smalltalk/HostMenuBar.st adds the close
	requests HostMenuBar gathers.)"

	| action |
	On == true ifFalse: [^self].
	[action _ nil.
	Lock critical: [Pending isEmpty ifFalse: [action _ Pending removeFirst]].
	action notNil]
		whileTrue: [(action at: 2) perform: (action at: 1)].
	HostMenuBar runCloses! !

!HostWindow methodsFor: 'events'!
handleEvent: kind with: a with: b with: c
	"Hand one event to the method for its kind.
	(smalltalk/HostMenuBar.st adds kind 8, a choice from the menu bar.)"

	kind = 1 ifTrue: [^self closeRequested].
	kind = 2 ifTrue: [^self resizedTo: a @ b].
	kind = 3 ifTrue: [^self mouseMovedTo: a @ b].
	kind = 4 ifTrue: [^self button: a downAt: b @ c].
	kind = 5 ifTrue: [^self button: a upAt: b @ c].
	kind = 6 ifTrue: [^self keyTyped: (Character value: a)].
	kind = 7 ifTrue: [^self activated: a = 1].
	kind = 8 ifTrue: [^self menuChosen: a]!
menuChosen: anInteger
	"An item of the host's menu bar was chosen. Only the display window
	gets these."! !

!HostScreenWindow methodsFor: 'events'!
menuChosen: anInteger
	HostMenuBar chosen: anInteger! !

!StandardSystemController methodsFor: 'menu messages'!
blueButtonActivity
	"(smalltalk/HostMenuBar.st: a host window has no blue-button menu; its
	title bar, edges and buttons move, resize, minimize and close it.)"

	(HostViewWindow isWindowed: view) ifTrue: [^Sensor waitNoButton].
	^super blueButtonActivity! !

!SystemDictionary methodsFor: 'initialize-release'!
install
	"Get connected back up to the hardware after a snapshot or quit.
	(smalltalk/HostVM.st adds HostVM install: give the VM the settings
	kept in the image. smalltalk/HostWindowing.st adds the first line and
	HostViewWindow install: the restart shows the real display, and opens
	the host windows again. smalltalk/HostMenuBar.st adds HostMenuBar
	install: hide the gray screen again.)"

	"Call the initialization code that depends on system parameters,
	in case we are coming up on a system different from the one
	that we quit or snapshot on."
	HostViewWindow useRealDisplay.
	CompiledMethod initialize.
	SmallInteger initialize.
	LargePositiveInteger initialize.
	LargeNegativeInteger initialize.

	DisplayScreen currentDisplay: Display.
	Cursor currentCursor: Cursor currentCursor.
	InputSensor install.
	LowSpaceProcess == nil ifFalse: [LowSpaceProcess terminate].
	LowSpaceSemaphore _ Semaphore new.
	LowSpaceProcess _ [self lowSpaceNotificationLoop] newProcess.
	LowSpaceProcess priority: Processor lowIOPriority.
	LowSpaceProcess resume.
	self resetSpaceLimits.
	HostVM install.
	HostViewWindow install.
	HostMenuBar install! !

HostMenuBar start.
Transcript show: (HostMenuBar isOn
	ifTrue: ['Host menu bar ready.']
	ifFalse: ['No host menu bar: the gray screen stays.']); cr!
