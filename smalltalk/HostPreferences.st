"The Mac app's Settings window and the image in step: the text's font
and size, and the size of new windows, as the host gives them (host
settings, primitive 177), from its settings file when the image starts
and from the Settings window while it runs. The image tells the host the
font and size it uses after every change, such as one from the Format
menu, and the bitmap families it has (primitive 187), so that the
Settings window shows them.

Host settings read:
	FontFamily	a bitmap family, or 'Smalltalk-80 fonts' for the
			image's own fonts
	FontPoints	the size of the text in host points
	WindowExtent	the size of a new window in Smalltalk pixels, as
			'320@240'
Host settings set:
	FontFamilies	the bitmap families, each followed by a tab
	FontFamily, FontPoints	as above, the ones in use

The host asks the image to read the settings again with the menu bar
item applySettings (13). A new window opens at WindowExtent, without
growing with the font. Without these settings everything stays as
before.

Needs smalltalk/HostFonts.st (and what it needs) first."!

Object subclass: #HostPreferences
	instanceVariableNames: ''
	classVariableNames: ''
	poolDictionaries: ''
	category: 'System-Host'!

!HostPreferences class methodsFor: 'accessing'!
imageFonts
	"Answer the name that stands for the image's own fonts."

	^'Smalltalk-80 fonts'!
windowExtent
	"Answer the size of a new window the host gives, a Point, or nil."

	| value at x y |
	value _ self primGet: 'WindowExtent'.
	value isNil ifTrue: [^nil].
	at _ value indexOf: $@.
	at < 2 ifTrue: [^nil].
	x _ Integer readFromString: (value copyFrom: 1 to: at - 1).
	y _ Integer readFromString: (value copyFrom: at + 1 to: value size).
	(x isNil or: [y isNil]) ifTrue: [^nil].
	(x > 0 and: [y > 0]) ifFalse: [^nil].
	^x @ y! !

!HostPreferences class methodsFor: 'host settings'!
takeFonts
	"Take the font and size the host gives, if any, without showing them."

	| family points |
	family _ self primGet: 'FontFamily'.
	points _ self primGet: 'FontPoints'.
	points isNil ifFalse: [points _ Integer readFromString: points].
	(family isNil and: [points isNil]) ifTrue: [^self].
	family isNil
		ifTrue: [family _ HostFonts family]
		ifFalse: [family = self imageFonts ifTrue: [family _ nil]].
	points isNil ifTrue: [points _ HostFonts points].
	HostFonts setFamily: family points: points!
apply
	"The host changed its settings (the Settings window): use the font and
	size it gives now. HostFonts useFonts tells the host what is in use."

	self takeFonts.
	HostFonts useFonts!
report
	"Tell the host the bitmap families, and the font and size in use."

	| families |
	families _ WriteStream on: (String new: 100).
	HostFonts families do: [:each | families nextPutAll: each; tab].
	self primSet: 'FontFamilies' to: families contents.
	self primSet: 'FontFamily' to: (HostFonts isUsingHostFonts
		ifTrue: [HostFonts family]
		ifFalse: [self imageFonts]).
	self primSet: 'FontPoints' to: HostFonts points printString! !

!HostPreferences class methodsFor: 'private'!
primGet: aString
	"Answer the value of the host setting named aString, or nil."

	<primitive: 177>
	^nil!
primSet: aString to: valueString
	"Set the host setting named aString to valueString, for the host to
	see. Answer nil if the host cannot."

	<primitive: 187>
	^nil! !

!HostFonts class methodsFor: 'settings'!
setFamily: aString points: anInteger
	"Keep the family aString (nil for the image's own fonts) and the size
	anInteger without showing them yet (smalltalk/HostPreferences.st)."

	Family _ aString.
	Points _ (anInteger max: 6) min: 48! !

!HostFonts class methodsFor: 'starting and snapshots'!
install
	"The image (re)started, or a snapshot was written: set the text in the
	family again. (smalltalk/HostPreferences.st: first take the font and size
	the host gives, then tell the host what is in use.)"

	HostPreferences takeFonts.
	Family isNil ifTrue: [^HostPreferences report].
	self useFonts! !

!HostFonts class methodsFor: 'private'!
useFonts
	"Set the text in the family, or in the image's own fonts if there is
	none or the image has no such family, and show all windows again.
	(smalltalk/HostPreferences.st: then tell the host what is in use.)"

	| fonts |
	self rememberImageFonts.
	fonts _ Family isNil ifTrue: [nil] ifFalse: [self hostFonts].
	fonts isNil
		ifTrue:
			[InUse == true ifTrue:
				[self putFonts: ImageFonts lineGrid: ImageLineGrid baseline: ImageBaseline.
				InUse _ false.
				self redisplay]]
		ifFalse:
			[self putFonts: fonts
				lineGrid: (fonts inject: 0 into: [:m :f | m max: f height])
				baseline: (fonts inject: 0 into: [:m :f | m max: f ascent]).
			InUse _ true.
			self redisplay].
	HostPreferences report! !

!HostMenuBar class methodsFor: 'starting and stopping'!
start
	"Hide the gray screen and take the commands from the host's menu bar.
	HostMenuBar start
	(smalltalk/HostFonts.st adds the Format menu's commands,
	smalltalk/HostPreferences.st applySettings.)"

	HostViewWindow isOn ifFalse: [^self].
	Messages _ #(restoreDisplay openFileList openBrowser openWorkspace
		openTranscript openSystemWorkspace saveImage quitImage saveAndQuit
		biggerText smallerText chooseFont applySettings).
	Prompting _ nil.
	self installEditKeys.
	On _ (self primMenuBar: true) == true! !

!HostMenuBar class methodsFor: 'commands'!
run: aSymbol
	"Run the command aSymbol: one of the screen menu's, in the key window,
	or one of the Image menu's.
	(smalltalk/HostFonts.st adds the Format menu's commands,
	smalltalk/HostPreferences.st applySettings.)"

	aSymbol == #applySettings ifTrue: [^HostPreferences apply].
	HostViewWindow selectDisplayFor: HostViewWindow key.
	(#(saveImage quitImage saveAndQuit) includes: aSymbol)
		ifTrue: [^self perform: aSymbol].
	(#(biggerText smallerText chooseFont) includes: aSymbol)
		ifTrue: [^HostFonts perform: aSymbol].
	ScheduledControllers screenController perform: aSymbol! !

!HostViewWindow class methodsFor: 'control'!
defaultExtentFor: aView
	"Answer the size of a new window for aView. (smalltalk/HostFonts.st:
	grown with the text's line grid, so that a pane holds as many lines in
	a bigger font as with the image's own fonts, 16 pixels a line.
	smalltalk/HostPreferences.st: the size the host gives instead, if any,
	not grown.)"

	| extent grid |
	extent _ HostPreferences windowExtent.
	extent isNil ifFalse: [^aView minimumSize max: extent].
	grid _ (TextConstants at: #DefaultTextStyle) lineGrid max: 16.
	^aView minimumSize max: 480 * grid // 16 @ (320 * grid // 16)! !

HostMenuBar isOn ifTrue: [HostMenuBar start].
HostFonts install!
