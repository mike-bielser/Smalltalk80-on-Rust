"Smalltalk windows as host windows, for the Smalltalk-80 V2 image: each
browser, workspace, transcript, inspector, debugger and notifier is a
window of its own on the host's screen, with the host's title bar, close
button, moving, resizing, minimizing and full screen, instead of a framed
area of the one display. Step W5 of docs/design/native-windows.md. Needs
smalltalk/HostWindows.st first, and primitives 170-176:

	HostViewWindow start	(move the windows out; new ones open outside)
	HostViewWindow stop	(move them back into the display)

How it works. Each StandardSystemView gets a form of its own, the size of
the window, with the view's top left corner at 0@0, shown in a host
window that feeds the image's ordinary input (primitive 176): the mouse
point is in that form's coordinates. The global Display names the form of
the window whose controller runs; the real display (the one the display
window shows) keeps only the gray background and the screen menu.

Only the controller of the key window (the one the host gives the
keyboard, Key here) keeps control. When the user picks another window,
the running controllers see the cursor far away (InputSensor>>cursorPoint)
and give up control as they would when the cursor leaves a view; the
scheduler then starts the key window's controller. Close requests and
resizing from the host wait in Pending until the scheduler runs them, in
the user interface process, so a window never changes under its running
controller.

The view's own label is not drawn: the host's title bar shows it. The
window menu's under, move, frame and collapse do nothing: the host's title
bar, edges and minimize button do that.

Not yet (later steps of the design note): pop-up menus and prompts are
drawn inside the window they belong to, so a big menu in a small window is
cut off; projects are not supported; output to a window whose controller
does not run (the Transcript during a do-it in a workspace) draws into its
own form only for the Transcript."!

HostWindow subclass: #HostViewWindow
	instanceVariableNames: 'controller view newExtent '
	classVariableNames: 'Key Lock On Pending RealDisplay Views '
	poolDictionaries: ''
	category: 'System-Host'!

HostWindow subclass: #HostScreenWindow
	instanceVariableNames: ''
	classVariableNames: ''
	poolDictionaries: ''
	category: 'System-Host'!

!HostWindow class methodsFor: 'primitives'!
primWindow: anInteger input: aBoolean
	"Make the window's mouse and keys the image's ordinary input
	(aBoolean true), in the coordinates of its form, or events of the
	window (false). Answer nil if no such window is open."

	<primitive: 176>
	^nil! !

!HostViewWindow class methodsFor: 'starting and stopping'!
start
	"Move the scheduled windows into host windows of their own; windows
	opened from now on open outside too.
	HostViewWindow start"

	| controllers |
	On == true ifTrue: [^self].
	RealDisplay _ Display.
	Views _ IdentityDictionary new.
	Pending _ OrderedCollection new.
	Lock _ Semaphore forMutualExclusion.
	HostScreenWindow new setScreen.
	EventProcess priority: Processor userInterruptPriority.
	On _ true.
	Key _ ScheduledControllers screenController.
	controllers _ ScheduledControllers scheduledControllers.
	controllers reverseDo:
		[:c | c == ScheduledControllers screenController ifFalse: [self adopt: c]].
	ScheduledControllers restore.
	self selectDisplayFor: ScheduledControllers activeController!
stop
	"Move the windows back into the display, one below the other.
	HostViewWindow stop"

	| at |
	On == true ifFalse: [^self].
	On _ false.
	Smalltalk at: #Display put: RealDisplay.
	at _ 20 @ 30.
	Views copy do:
		[:w |
		w view align: w view displayBox origin with: at.
		at _ at + (20 @ 30).
		w close].
	Views _ IdentityDictionary new.
	Pending _ OrderedCollection new.
	Key _ nil.
	ScheduledControllers restore!
isOn
	"Answer whether the Smalltalk windows are host windows."

	^On == true! !

!HostViewWindow class methodsFor: 'windows'!
adopt: aController
	"Give aController's view a form and host window of its own."

	| view box window |
	view _ aController view.
	view isCollapsed ifTrue: [view expand].
	box _ view displayBox.
	view align: box origin with: 0 @ 0.
	window _ self new setController: aController form: (DisplayScreen extent: box extent).
	Views at: aController put: window.
	Key _ aController.
	self drawFor: view do: [view display]!
windowFor: aView
	"Answer the host window of aView's top view, or nil."

	| top |
	On == true ifFalse: [^nil].
	aView == nil ifTrue: [^nil].
	top _ aView topView.
	^Views detect: [:w | w view == top] ifNone: [nil]!
isWindowed: aView
	^(self windowFor: aView) notNil!
formFor: aController
	"Answer the form aController's view draws in."

	| w |
	aController == nil ifTrue: [^RealDisplay].
	w _ Views at: aController ifAbsent: [nil].
	w == nil ifTrue: [^RealDisplay].
	^w form!
realDisplay
	"Answer the form the display window shows."

	On == true ifFalse: [^Display].
	^RealDisplay!
defaultExtentFor: aView
	"Answer the size of a new window for aView."

	^aView minimumSize max: 480 @ 320! !

!HostViewWindow class methodsFor: 'control'!
key
	"Answer the controller of the key window."

	^Key!
key: aController
	"The host made aController's window the key window."

	Key _ aController!
keepsControl: aController
	"Answer whether aController may go on running: its window is the key
	window and no close or resize waits."

	On == true ifFalse: [^true].
	^Key == aController and: [Pending isEmpty]!
filterPoint: aPoint
	"Answer the cursor point as the running controller sees it: far away
	when its window is no longer the key window or the scheduler has work,
	so that it gives up control."

	| c |
	On == true ifFalse: [^aPoint].
	c _ ScheduledControllers activeController.
	(c == nil or: [self keepsControl: c]) ifTrue: [^aPoint].
	^-10000 @ -10000!
selectDisplayFor: aController
	"Make Display the form aController's view draws in."

	On == true ifFalse: [^self].
	Smalltalk at: #Display put: (self formFor: aController)!
drawFor: aView do: aBlock
	"Evaluate aBlock with Display the form aView draws in."

	| old w |
	On == true ifFalse: [^aBlock value].
	w _ self windowFor: aView.
	old _ Display.
	Smalltalk at: #Display put: (w == nil ifTrue: [RealDisplay] ifFalse: [w form]).
	aBlock value.
	Smalltalk at: #Display put: old! !

!HostViewWindow class methodsFor: 'scheduling'!
scheduled: aController
	"aController was just scheduled: give its view a window."

	On == true ifFalse: [^self].
	aController == ScheduledControllers screenController ifTrue: [^self].
	(self isWindowed: aController view) ifTrue: [^Key _ aController].
	self adopt: aController!
unscheduled: aController
	"aController is no longer scheduled: close its window."

	| w |
	On == true ifFalse: [^self].
	w _ Views at: aController ifAbsent: [nil].
	w == nil ifTrue: [^self].
	w close.
	Key == aController ifTrue:
		[Key _ ScheduledControllers screenController.
		ScheduledControllers scheduledControllers do:
			[:c | (Key == ScheduledControllers screenController
					and: [self isWindowed: c view]) ifTrue: [Key _ c]]]!
pend: anArray
	"Note an action for the scheduler: a symbol and a window."

	Lock critical: [Pending addLast: anArray]!
runPending
	"Run the close requests and resizes that wait. Sent by the scheduler,
	when no controller runs."

	| action |
	On == true ifFalse: [^self].
	[action _ nil.
	Lock critical: [Pending isEmpty ifFalse: [action _ Pending removeFirst]].
	action notNil]
		whileTrue: [(action at: 2) perform: (action at: 1)]! !

!HostViewWindow class methodsFor: 'snapshots'!
useRealDisplay
	"Make Display the real display again, for a snapshot or a change of
	the display's size, which replace that form (DisplayScreen class>>
	displayExtent:)."

	On == true ifTrue: [Smalltalk at: #Display put: RealDisplay]!
install
	"The image (re)started or a snapshot was written: open again the host
	windows a restart closed."

	| closed |
	On == true ifFalse: [^self].
	self primWindowSemaphore: EventSemaphore.
	"All found first: a reopened window may get the number of one not yet
	reopened."
	closed _ Views select: [:w | (HostWindow primWindow: w id input: true) == nil].
	closed do: [:w | Windows removeKey: w id ifAbsent: []].
	closed do: [:w | w reopen].
	self selectDisplayFor: ScheduledControllers activeController! !

!HostViewWindow methodsFor: 'accessing'!
controller
	^controller!
view
	^view! !

!HostViewWindow methodsFor: 'events'!
activated: aBoolean
	aBoolean ifTrue: [HostViewWindow key: controller]!
closeRequested
	"The user clicked the close button: close the window as its window
	menu would, once its controller gave up control."

	HostViewWindow pend: (Array with: #closeNow with: self)!
resizedTo: extent
	newExtent == nil ifTrue: [HostViewWindow pend: (Array with: #resizeNow with: self)].
	newExtent _ extent! !

!HostViewWindow methodsFor: 'pending'!
closeNow
	(ScheduledControllers scheduledControllers includes: controller) ifFalse: [^self].
	Smalltalk at: #Display put: form.
	controller model changeRequest ifFalse: [^self].
	controller closeAndUnschedule!
resizeNow
	"Lay the view out again for the window's new size, and draw it."

	| extent |
	extent _ newExtent.
	newExtent _ nil.
	(view == nil or: [extent == nil]) ifTrue: [^self].
	extent _ extent max: view minimumSize.
	view window: view window viewport: (0 @ 0 extent: extent).
	self form: (DisplayScreen extent: extent).
	HostViewWindow drawFor: view do:
		[view display.
		HostViewWindow key == controller
			ifTrue: [view emphasize]
			ifFalse: [view deEmphasize]]! !

!HostViewWindow methodsFor: 'private'!
setController: aController form: aForm
	controller _ aController.
	view _ aController view.
	self setForm: aForm title: view label.
	HostWindow primWindow: id input: true!
reopen
	"Open the host window again after a restart."

	self setController: controller form: form.
	Views at: controller put: self!
close
	Views removeKey: controller ifAbsent: [].
	super close! !

!HostScreenWindow methodsFor: 'events'!
activated: aBoolean
	"The display window became the key window: the screen menu may run."

	aBoolean ifTrue: [HostViewWindow key: ScheduledControllers screenController]!
closeRequested! !

!HostScreenWindow methodsFor: 'private'!
setScreen
	"Stand for the display window, number 0 for its focus events."

	id _ 0.
	form _ Display.
	title _ 'Smalltalk-80'.
	HostWindow register: self! !

!ControlManager methodsFor: 'accessing'!
screenController
	"Answer the controller of the screen background. (smalltalk/
	HostWindowing.st)"

	^screenController! !

!ControlManager methodsFor: 'accessing'!
activeController: aController
	"Set aController to be the currently active controller.  Give the user control in it.
	(smalltalk/HostWindowing.st adds the first line: draw in its window's form.)"

	HostViewWindow selectDisplayFor: aController.
	activeController _ aController.
	self promote: activeController.
	activeControllerProcess _
			[activeController startUp.
			self searchForActiveController] newProcess.
	activeControllerProcess priority: Processor userSchedulingPriority.
	activeControllerProcess resume! !

!ControlManager methodsFor: 'scheduling'!
schedulePassive: aController
	"Make aController be scheduled as a scheduled controller, but not the active one.
	Put it at the beginning of the ordered collection of controllers.
	(smalltalk/HostWindowing.st adds the last line: give it a host window.)"

	scheduledControllers addFirst: aController.
	HostViewWindow scheduled: aController!
searchForActiveController
	"Find a scheduled controller that wants control and give control to it.  If none
	wants control, then see if the System Menu has been requested.
	(smalltalk/HostWindowing.st adds: run the host windows' close requests
	and resizes first, and look in the key window's form.)"

	| aController |
	activeController _ nil.
	activeControllerProcess _ Processor activeProcess.
	[Processor yield.
	 HostViewWindow runPending.
	 HostViewWindow selectDisplayFor: HostViewWindow key.
	 aController _ scheduledControllers
		detect:
			[:aController |
			aController isControlWanted and:
				[aController ~~ screenController]]
		ifNone:
			[screenController isControlWanted
				ifTrue: [screenController]
				ifFalse: [nil]].
	aController isNil]
		whileTrue.
	self activeController: aController.
	Processor terminateActive!
unschedule: aController
	"Remove the view, aController, from the collection of scheduled controllers.
	(smalltalk/HostWindowing.st adds the last line: close its host window.)"

	scheduledControllers remove: aController ifAbsent: [].
	HostViewWindow unscheduled: aController! !

!ControlManager methodsFor: 'displaying'!
restore
	"Clear the screen to gray and then redisplay all the scheduled views.
	(smalltalk/HostWindowing.st: each in the form it draws in.)"

	self unschedule: screenController.
	self scheduleOnBottom: screenController.
	screenController view window: HostViewWindow realDisplay boundingBox.
	scheduledControllers reverseDo:
		[:aController |
		HostViewWindow
			drawFor: aController view
			do: [aController view display; deEmphasize]].
	Cursor normal show! !

!ControlManager methodsFor: 'private'!
scheduled: aController from: aProcess
	"(smalltalk/HostWindowing.st: a host window keeps the cursor where it
	is, and is drawn in its own form.)"

	activeControllerProcess==aProcess
		ifTrue:
			[activeController ~~ nil
					ifTrue: [activeController controlTerminate].
			(HostViewWindow isWindowed: aController view)
				ifFalse: [aController centerCursorInView].
			self activeController: aController]
		ifFalse:
			[HostViewWindow drawFor: aController view do: [aController view display]]! !

!InputSensor methodsFor: 'cursor'!
cursorPoint
	"Answer a Point indicating the cursor location. (smalltalk/
	HostWindowing.st: far away for a controller whose host window is not
	the key window.)"

	^HostViewWindow filterPoint: self mousePoint - CurrentCursor offset! !

!ScreenController methodsFor: 'control defaults'!
isControlWanted
	"(smalltalk/HostWindowing.st: only while the display window is the key
	window.)"

	^(HostViewWindow keepsControl: self)
		and: [self viewHasCursor and: [sensor yellowButtonPressed]]! !

!StandardSystemController methodsFor: 'control defaults'!
isControlActive
	"(smalltalk/HostWindowing.st: a host window's controller runs while
	its window is the key window.)"

	(HostViewWindow isWindowed: view)
		ifTrue: [^status == #active and: [HostViewWindow keepsControl: self]].
	^status == #active
		and: [sensor anyButtonPressed
				ifTrue: [view containsPoint: sensor cursorPoint]
				ifFalse: [true]]!
isControlWanted
	"(smalltalk/HostWindowing.st: a host window's controller wants control
	when its window is the key window.)"

	(HostViewWindow isWindowed: view)
		ifTrue: [^HostViewWindow keepsControl: self].
	^self viewHasCursor! !

!StandardSystemController methodsFor: 'menu messages'!
collapse
	"Get the receiver's view to change to a collapsed view on the screen.
	(smalltalk/HostWindowing.st: a host window minimizes with its own
	button instead.)"

	(HostViewWindow isWindowed: view) ifTrue: [^self].
	view erase; collapse; display.
	self move.!
expand
	"The receiver's view was collapsed;  open it again and ask the user to
	designate its rectangular area. (smalltalk/HostWindowing.st: a host
	window is resized at its edges instead.)"

	(HostViewWindow isWindowed: view) ifTrue: [^self].
	view erase.
	view expand.
	view resize.
	view displayEmphasized!
move
	"Ask the user to designate a new origan position for the recevier's view.
	(smalltalk/HostWindowing.st: a host window moves by its title bar
	instead.)"
	| form |
	(HostViewWindow isWindowed: view) ifTrue: [^self].
	Sensor cursorPoint: view labelDisplayBox origin.
	view deEmphasize.
	form _ Form fromDisplay: (view labelDisplayBox).
	view erase.
	Cursor origin showWhile:
		[form follow: [Sensor cursorPoint] while: [Sensor noButtonPressed]].

	view align: view labelDisplayBox origin
		with: sensor cursorPoint.
	view displayEmphasized.!
under
	"Deactive the receiver's scheduled view and pass control to any view that
	might be positioned directly underneath it and the cursor.
	(smalltalk/HostWindowing.st: host windows are put behind others by
	the host.)"

	(HostViewWindow isWindowed: view) ifTrue: [^self].
	status _ #inactive! !

!StandardSystemView methodsFor: 'label access'!
label: aString
	"Set aString to be the receiver's label. (smalltalk/HostWindowing.st:
	a host window shows it in its title bar.)"
	| w |
	aString == nil
		ifTrue:
			[labelText _ nil.
			labelFrame region: (0 @ 0 extent: 0 @ 0)]
		ifFalse:
			[labelText _ aString asParagraph.
			labelFrame region: (0 @ 0 extent: labelText boundingBox width + 8 @ 20)].
	w _ HostViewWindow windowFor: self.
	w == nil ifFalse: [w title: self label]! !

!StandardSystemView methodsFor: 'framing'!
erase
	"Clear the display box of the receiver to be gray, as in the screen background.
	(smalltalk/HostWindowing.st: a host window just closes.)"

	(HostViewWindow isWindowed: self) ifTrue: [^isLabelComplemented _ false].
	self clear: Form gray.
	Display fill: self labelDisplayBox region mask: Form gray.
	isLabelComplemented _ false!
resize
	"Determine the rectangular area for the receiver, adjusted to the minimum
	and maximum sizes. (smalltalk/HostWindowing.st: with host windows, a
	default size, which the user changes at the window's edges.)"

	| aRectangle |
	HostViewWindow isOn ifTrue:
		[^self window: self window
			viewport: (0 @ 0 extent: (HostViewWindow defaultExtentFor: self))].
	aRectangle _ self getFrame.
	aRectangle _ aRectangle origin extent:
					((aRectangle extent max: minimumSize) min: maximumSize).
	self window: self window viewport: aRectangle.! !

!StandardSystemView methodsFor: 'displaying'!
displayView
	"(smalltalk/HostWindowing.st: a host window's title bar shows the
	label.)"
	| clippingBox labelDisplayBox |
	(HostViewWindow isWindowed: self) ifTrue: [^self].
	clippingBox _ self clippingBox.
	labelDisplayBox _ self labelDisplayBox.
	(labelDisplayBox intersect: clippingBox) displayOn: Display.
	labelText isNil
		ifFalse:
			[labelText
				displayOn: Display
				at: (labelDisplayBox center -
						(labelText boundingBox center -
							labelText boundingBox topLeft))
				clippingBox: clippingBox]! !

!StandardSystemView methodsFor: 'private'!
reverseLabel
	"(smalltalk/HostWindowing.st: a host window's title bar shows whether
	it is active.)"

	(HostViewWindow isWindowed: self) ifTrue: [^self].
	labelText isNil ifFalse: [Display reverse: self labelDisplayBox inside]! !

!TextCollectorController methodsFor: 'entry control'!
appendEntry
	"Append the text in the model's writeStream to the editable text.
	(smalltalk/HostWindowing.st: drawn in the Transcript's own form, also
	while another window's controller runs.)"
	"revised 9/14/82 SBP"

	view topView isCollapsed
		ifTrue:
			[paragraph text replaceFrom: 1 to: paragraph text size with: model contents]
		ifFalse:
			[HostViewWindow drawFor: view do:
				[self deselect.
				paragraph text size > model characterLimit ifTrue:
					[paragraph removeFirstChars: paragraph text size - (model characterLimit//2)].
				self selectWithoutComp: paragraph text size + 1.
				self replaceSelectionWith: model nextEntry asText.
				self selectWithoutComp: paragraph text size + 1.
				self selectAndScroll.
				self deselect.
				model contents: paragraph text]]! !

!SystemDictionary methodsFor: 'snapshot and quit'!
snapshotAs: imageFilePrefix thenQuit: quitIfTrue
	"Write the OT and Data of this Smalltalk out on an external file.  Answer true if the snapshot was just created.
	(smalltalk/HostWindowing.st adds the first line: the snapshot shrinks
	and grows the real display, not a host window's form.)"

	| height justSnapped |
	HostViewWindow useRealDisplay.
	Cursor execute show.
	self logChange: '''----SNAPSHOT----'''.
	Disk == nil
		ifFalse:	"install as snapshot file and update creation time"
			[(FileStream fileNamed: imageFilePrefix, '.im') beSnapshotFile; readWrite; close].
	self releaseExternalViews.
	Transcript cr; show: 'Snapshot at: ', Time dateAndTimeNow printString.
	height _ Display height.
	DisplayScreen displayHeight: (height min: 100).  "Minimize display space on snapshot"
	Delay preSnapshot.
	Cursor wait show.
	justSnapped _ self snapshotPrimitive isNil.
	justSnapped & quitIfTrue
		ifTrue:
			[self quitPrimitive]
		ifFalse:
			[Delay postSnapshot.
			DisplayScreen displayHeight: height.
			self install].
	Cursor normal show.
	^justSnapped! !

!DisplayScreen class methodsFor: 'display box access'!
displayExtent: extent 
	"Make the width and height of the current display screen form be extent.
	(smalltalk/HostWindowing.st adds the first and the last line: change
	the real display, not a host window's form.)"

	| w h |
	HostViewWindow useRealDisplay.
	w _ extent x truncateTo: 32.
	h _ extent y truncateTo: 2.
	DisplayScreen currentDisplay: 
		(DisplayScreen new
			extent: w @ 16
			offset: 0 @ 0
			bits: (DisplayBitmap new: w // 16 * 16)).
	"shrink to 16 to release old bitmap"
	DisplayScreen currentDisplay: 
		(DisplayScreen new
			extent: w @ h
			offset: 0 @ 0
			bits: (DisplayBitmap new: w // 16 * h)).
	"now grow to new size"
	ScheduledControllers restore.
	HostViewWindow selectDisplayFor: ScheduledControllers activeController! !

!DisplayScreen class methodsFor: 'display box access'!
boundingBox
	"Answer the bounding box for the form representing the current display screen.
	(smalltalk/HostWindowing.st: the real display's, also while Display is
	a host window's form.)"

	^HostViewWindow realDisplay boundingBox! !

!SystemDictionary methodsFor: 'initialize-release'!
install
	"Get connected back up to the hardware after a snapshot or quit.
	(smalltalk/HostVM.st adds HostVM install: give the VM the settings
	kept in the image. smalltalk/HostWindowing.st adds the first and the
	last line: the restart shows the real display, and opens the host
	windows again.)"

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
	HostViewWindow install! !

HostViewWindow start.
Transcript show: 'Host windowing ready.'; cr!
