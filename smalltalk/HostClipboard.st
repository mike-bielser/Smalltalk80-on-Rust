"Plain-text clipboard exchange between the Smalltalk-80 V2 image and the
host, for text editors (ParagraphEditor and its subclasses).

Copy and cut still fill the image's own copy buffer (the class variable
CurrentSelection of ParagraphEditor), and also put the selection on the
host clipboard as plain text. Paste takes the host clipboard's text when
it holds something else than what the image last put there, as a plain
Text; otherwise it pastes the image's own buffer as before, which keeps
fonts and emphasis. When the VM offers no clipboard (primitives 166 and
167 fail, for example with st80 --no-clipboard or headless), everything
behaves as without this file.

The VM converts the text both ways: host line ends become carriage
returns, and characters the image's fonts cannot show become question
marks (see crates/st80-vm/src/clipboard.rs).

Paste works as on the Mac: after typing it goes in at the caret (the
original pasted over the text just typed), and afterwards the caret
stands after the pasted text (the original selected it).

Keys: Command-C, Command-X and Command-V copy, cut and paste. The VM sends
them only after this file asked for them (primitive 168), and the image
asks again each time it starts (InputState>>install). They arrive as key
codes the image's keyboard map understands: 127 (the Alto keyboard's Cut
character), 10 (Paste), and 2, which this file maps to a copy character of
its own (ParagraphEditor>>copyKey:). Primitives 166-168 are not used by the
Xerox image."!

Object subclass: #HostClipboard
	instanceVariableNames: ''
	classVariableNames: 'LastWritten '
	poolDictionaries: ''
	category: 'System-Host'!

!HostClipboard class methodsFor: 'accessing'!
put: aText
	"Put aText on the host clipboard as plain text, if the VM offers one."

	| string |
	string _ aText asString.
	"Copying an empty selection leaves the host clipboard alone, as on the
	Mac."
	string isEmpty ifTrue: [^self].
	(self primClipboardText: string) == true ifTrue: [LastWritten _ string]!
textOr: aText
	"Answer the text to paste: the host clipboard's text as a plain Text,
	or aText (the image's own copy buffer) if the host clipboard holds no
	text, cannot be read, or still holds what the image last put there."

	| string |
	string _ self primClipboardText.
	(string isNil or: [string = LastWritten]) ifTrue: [^aText].
	^string asText! !

!HostClipboard class methodsFor: 'initialize-release'!
install
	"Map the copy key code (2) to a character of its own (2, which no key
	of the Alto keyboard map produces) and that character to
	ParagraphEditor>>copyKey:, and ask the VM to send Command-C, -X and -V.
	Called when this file is filed in and each time the image starts."

	(InputSensor classPool at: #DefaultKeyboardMap)
		at: 2 + 1 put: (Character value: 2).
	(ParagraphEditor classPool at: #Keyboard)
		at: 2 + 1 put: #copyKey:.
	self primCommandKeys: true! !

!HostClipboard class methodsFor: 'private'!
primClipboardText
	"Answer a new String with the host clipboard's text, or nil if there
	is none or this VM offers no clipboard."

	<primitive: 166>
	^nil!
primClipboardText: aString
	"Put aString on the host clipboard. Answer true, or false if this VM
	offers no clipboard."

	<primitive: 167>
	^false!
primCommandKeys: aBoolean
	"Ask the VM to send Command-C, -X and -V as copy, cut and paste key
	codes, or not. Answer the old setting, or nil if this VM does not
	offer it."

	<primitive: 168>
	^nil! !

!ParagraphEditor methodsFor: 'menu messages'!
copySelection
	"Copy the current selection and store it in the shared buffer and on
	the host clipboard. (smalltalk/HostClipboard.st adds the host
	clipboard.)"

	CurrentSelection _ UndoSelection _ self selection.
	HostClipboard put: CurrentSelection!
cut
	"Cut out the current selection and redisplay the paragraph if
	necessary. The selection goes to the shared buffer and the host
	clipboard. (smalltalk/HostClipboard.st adds the host clipboard.)"

	self deselect.
	self closeTypeIn.
	self replaceSelectionWith: Text new.
	self selectAndScroll.
	self updateMarker.
	CurrentSelection _ UndoSelection copy.
	HostClipboard put: CurrentSelection!
paste
	"Paste the host clipboard's text, or the shared buffer if the host
	clipboard holds what the image last put there, over the current
	selection. Redisplay if necessary. (smalltalk/HostClipboard.st adds
	the host clipboard, and works as on the Mac: after typing, the paste
	goes in at the caret, where the original closed the type-in, which
	made the text just typed the selection, so the paste replaced it; and
	afterwards the caret stands after the pasted text, where the original
	selected it.)"

	self deselect.
	beginTypeInBlock _ nil.
	self replaceSelectionWith: (HostClipboard textOr: CurrentSelection).
	startBlock _ stopBlock copy.
	self selectAndScroll.
	self updateMarker! !

!ParagraphEditor methodsFor: 'editing'!
paste: characterStream
	"Paste: Command-V on the host keyboard. Characters typed just before,
	still waiting in characterStream, go in first. (smalltalk/
	HostClipboard.st adds that; the original dropped them.)"

	sensor keyboard.
	characterStream isEmpty
		ifFalse:
			[self replaceSelectionWith:
				(Text string: characterStream contents emphasis: emphasisHere).
			startBlock _ stopBlock copy].
	self paste.
	^true!
copyKey: characterStream
	"Copy the current selection: Command-C on the host keyboard."

	sensor keyboard.
	self copySelection.
	^true! !

!InputState methodsFor: 'initialize-release'!
install
	"Start the process that reads the input words. (smalltalk/
	HostClipboard.st adds the last line: ask the VM again for the
	Command keys, since the VM forgets that when the image stops.)"

	InputProcess == nil ifFalse: [InputProcess terminate].
	self initState.
	InputSemaphore _ Semaphore new.
	InputProcess _ [self run] newProcess.
	InputProcess priority: Processor lowIOPriority.
	InputProcess resume.
	self primInputSemaphore: InputSemaphore.
	HostClipboard install! !

HostClipboard install.
Transcript show: 'Host clipboard ready.'; cr!
