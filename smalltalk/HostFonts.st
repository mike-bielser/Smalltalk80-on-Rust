"Bitmap fonts for the text of the Smalltalk-80 V2 image: the text is set
in a bitmap font family kept in the image, drawn for black and white
pixels, such as Smalltalk Mono (smalltalk/HostBitmapFonts.st), at a size in
points, instead of the image's own fonts. The size uses the host's Scale
setting (primitive 177): how many host points one Smalltalk pixel covers.

A family is a set of strikes, filed in with bitmapFamily:bold:... (files
made by tools/bdf_to_smalltalk.py); a size picks the strike that fits it
best. The text is laid out and drawn by the image's own CharacterScanners,
as before. Before a snapshot the image's own fonts go back into the text
styles, and they take the family again when the image starts; the
strikes themselves stay in the image.

The image's text styles share one array of fonts, DefaultTextStyle's, with
the 24 fonts the emphasis keys choose from (Control-1 to Control-9,
Control-0, Control-Shift-1 and -2, bold, italic, underline: see
ParagraphEditor>>changeEmphasis:). Each of them is replaced by the
family in the same face (regular, bold or italic) and with the same
underlining; the image's 12 point fonts by the size two points larger. Where
the family has no bold or italic face, StrikeFont makes one up from the
regular face, as the image does for some of its own fonts.

	HostFonts family: 'Smalltalk Mono' points: 14
	HostFonts bigger. HostFonts smaller.	(the next size up or down)
	HostFonts useImageFonts	(back to the image's own fonts)
	HostFonts families	(the bitmap families in the image)

The Mac menu bar's Format menu (smalltalk/HostMenuBar.st) has Choose
Font (Command-T), a menu of those families and the image's own fonts with
the one in use checked, Bigger (Command-=) and Smaller (Command-minus).

Filing this in keeps the text as it is until a family is filed in and
chosen. Needs smalltalk/HostMenuBar.st (and what it needs) first: it adds
a line to SystemDictionary>>install and one to snapshotAs:thenQuit:."!

Object subclass: #HostFonts
	instanceVariableNames: ''
	classVariableNames: 'BitmapFonts Family ImageBaseline ImageFonts ImageLineGrid InUse Points '
	poolDictionaries: 'TextConstants '
	category: 'System-Host'!

!HostFonts class methodsFor: 'settings'!
family
	"Answer the name of the bitmap family the text is set in, or nil
	for the image's own fonts."

	^Family!
points
	"Answer the size of the text, in host points."

	^Points isNil ifTrue: [14] ifFalse: [Points]!
family: aString points: anInteger
	"Set the text in the bitmap family aString at anInteger points.
	Kept in the image; the text stays in the image's own fonts while the
	image has no such family."

	Family _ aString.
	Points _ (anInteger max: 6) min: 48.
	self useFonts!
family: aString
	self family: aString points: self points!
points: anInteger
	Family isNil ifTrue: [^self].
	self family: Family points: anInteger!
bigger
	"The next size up that looks different: one point or more, since at
	the host's Scale setting several sizes in points can come out the
	same in Smalltalk pixels, or pick the same strike of a bitmap
	family."

	self points: (self nextPoints: 1)!
smaller
	"The next size down that looks different."

	self points: (self nextPoints: -1)!
useImageFonts
	"Set the text in the image's own fonts again."

	Family _ nil.
	self useFonts!
families
	"Answer the names of the bitmap families kept in the image, sorted."

	^self bitmapFamilies!
isUsingHostFonts
	"Answer whether the text is set in a bitmap family now, not in the
	image's own fonts."

	^InUse == true! !

!HostFonts class methodsFor: 'bitmap fonts'!
bitmapFamily: family bold: aBoolean width: width height: height ascent: ascent xTable: anArray bits: hexString
	"Keep a strike of a bitmap font in the image, a font drawn for black and
	white pixels (smalltalk/HostBitmapFonts.st, made by
	tools/bdf_to_smalltalk.py). hexString holds the strike's words, row by
	row: four hexadecimal digits a word, or a letter from G to Z for 1 to 20
	words of zero."

	| form bits sizes font i k c |
	form _ Form new extent: width @ height.
	bits _ form bits.
	i _ 1.
	k _ 1.
	[k <= hexString size] whileTrue:
		[c _ hexString at: k.
		c digitValue > 15
			ifTrue:
				[i _ i + (c digitValue - 15).
				k _ k + 1]
			ifFalse:
				[bits at: i put: (self hexWordIn: hexString at: k).
				i _ i + 1.
				k _ k + 4]].
	self rememberImageFonts.
	font _ StrikeFont new.
	font
		hostName: family , height printString , (aBoolean ifTrue: ['b'] ifFalse: [''])
		glyphs: form
		xTable: anArray
		ascent: ascent
		descent: height - ascent
		stopConditions: (ImageFonts at: 1) stopConditions copy.
	BitmapFonts isNil ifTrue: [BitmapFonts _ Dictionary new].
	sizes _ BitmapFonts at: family ifAbsent: [BitmapFonts at: family put: OrderedCollection new].
	sizes copy do: [:each |
		((each at: 1) = height and: [(each at: 2) = aBoolean]) ifTrue: [sizes remove: each]].
	sizes add: (Array with: height with: aBoolean with: font)!
bitmapFamilies
	"Answer the names of the bitmap families kept in the image, sorted."

	BitmapFonts isNil ifTrue: [^Array new].
	^(BitmapFonts keys asSortedCollection: [:a :b | a <= b]) asArray!
bitmapSizes: family
	"Answer the heights in pixels a bitmap family comes in, sorted."

	| sizes |
	sizes _ Set new.
	BitmapFonts isNil ifTrue: [^Array new].
	(BitmapFonts at: family ifAbsent: [#()]) do: [:each | sizes add: (each at: 1)].
	^(sizes asSortedCollection: [:a :b | a <= b]) asArray!
removeBitmapFamily: family
	BitmapFonts isNil ifFalse: [BitmapFonts removeKey: family ifAbsent: []]! !

!HostFonts class methodsFor: 'menu commands'!
biggerText
	"The Format menu's Bigger."

	self bigger!
smallerText
	"The Format menu's Smaller."

	self smaller!
chooseFont
	"The Format menu's Choose Font: a menu of the bitmap families and the
	image's own fonts, the one in use checked."

	| names labels menu index now |
	names _ self families.
	labels _ WriteStream on: (String new: 200).
	names do: [:n | labels nextPutAll: n; cr].
	labels nextPutAll: 'Smalltalk-80 fonts'.
	menu _ PopUpMenu
		labels: labels contents
		lines: (names isEmpty ifTrue: [nil] ifFalse: [Array with: names size]).
	now _ names size + 1.
	InUse == true ifTrue:
		[1 to: names size do: [:i | (names at: i) = Family ifTrue: [now _ i]]].
	HostMenuBar primPopUpCheck: now.
	index _ menu startUp: #redButton withHeading:
		'Font (' , self points printString , ' points)'.
	HostMenuBar primPopUpCheck: nil.
	(index isNil or: [index = 0]) ifTrue: [^self].
	index > names size
		ifTrue: [self useImageFonts]
		ifFalse: [self family: (names at: index)]! !

!HostFonts class methodsFor: 'starting and snapshots'!
install
	"The image (re)started, or a snapshot was written: set the text in the
	family again."

	Family isNil ifTrue: [^self].
	self useFonts!
releaseForSnapshot
	"Put the image's own fonts back in the text styles, so that a snapshot
	opens with them where the family is gone. No redisplay: install
	follows at once."

	InUse == true ifFalse: [^self].
	self putFonts: ImageFonts lineGrid: ImageLineGrid baseline: ImageBaseline.
	InUse _ false! !

!HostFonts class methodsFor: 'private'!
useFonts
	"Set the text in the family, or in the image's own fonts if there is
	none or the image has no such family, and show all windows again."

	| fonts |
	self rememberImageFonts.
	fonts _ Family isNil ifTrue: [nil] ifFalse: [self hostFonts].
	fonts isNil
		ifTrue:
			[InUse == true ifFalse: [^self].
			self putFonts: ImageFonts lineGrid: ImageLineGrid baseline: ImageBaseline.
			InUse _ false]
		ifFalse:
			[self putFonts: fonts
				lineGrid: (fonts inject: 0 into: [:m :f | m max: f height])
				baseline: (fonts inject: 0 into: [:m :f | m max: f ascent]).
			InUse _ true].
	self redisplay!
rememberImageFonts
	"Keep the image's own fonts, the first time."

	ImageFonts isNil ifFalse: [^self].
	ImageFonts _ DefaultTextStyle fontArray copy.
	ImageLineGrid _ DefaultTextStyle lineGrid.
	ImageBaseline _ DefaultTextStyle baseline!
hostFonts
	"Answer an Array of the family's fonts standing for the image's own,
	one for one, or nil if the image has no such family."

	| made fonts image fontName digits big bold italic extra key font |
	made _ Dictionary new.
	fonts _ Array new: ImageFonts size.
	1 to: ImageFonts size do:
		[:i |
		image _ ImageFonts at: i.
		fontName _ image name.
		digits _ fontName select: [:c | c isDigit].
		big _ digits = '12'.
		bold _ fontName last = $b or: [fontName last = $B].
		italic _ (fontName last = $i or: [fontName last = $I])
			or: [(image emphasis bitAnd: 2) ~= 0].
		"Underlining, striking out, sub- and superscript stay; synthetic bold and
		italic become the face."
		extra _ image emphasis bitAnd: 252.
		key _ (big ifTrue: [4] ifFalse: [0]) + (bold ifTrue: [2] ifFalse: [0])
			+ (italic ifTrue: [1] ifFalse: [0]).
		font _ made at: key ifAbsent:
			[made at: key put: (self fontBig: big bold: bold italic: italic)].
		font isNil ifTrue: [^nil].
		fonts at: i put: (extra = 0
			ifTrue: [font]
			ifFalse: [font emphasized: extra named: font name])].
	^fonts!
fontBig: big bold: bold italic: italic
	"Answer a StrikeFont of the family, or nil if the image has none."

	| points |
	points _ big ifTrue: [self points + 2] ifFalse: [self points].
	(BitmapFonts notNil and: [BitmapFonts includesKey: Family]) ifFalse: [^nil].
	^self bitmapFontFor: (self pixelsFor: points) bold: bold italic: italic!
bitmapEntryFor: pixels
	"Answer the entry {height. bold. strike} of the bitmap family whose
	height comes closest to that of a font of pixels pixels (about 1.2
	times it) without going over, or the smallest; nil if it has none."

	| want best |
	want _ pixels * 6 + 2 // 5.
	best _ nil.
	(BitmapFonts at: Family) do:
		[:each |
		(best isNil
			or: [((each at: 1) <= want and: [(best at: 1) > want or: [(each at: 1) > (best at: 1)]])
			or: [(best at: 1) > want and: [(each at: 1) < (best at: 1)]]])
			ifTrue: [best _ each]].
	^best!
bitmapFontFor: pixels bold: bold italic: italic
	"Answer a copy of the strike of the bitmap family whose height comes
	closest to that of a font of pixels pixels (about 1.2 times it) without
	going over, or the smallest. Faces it lacks are made up."

	| best font |
	best _ self bitmapEntryFor: pixels.
	best isNil ifTrue: [^nil].
	"The same height in the bold face, if there is one."
	bold ifTrue:
		[(BitmapFonts at: Family) do:
			[:each | ((each at: 1) = (best at: 1) and: [each at: 2]) ifTrue: [best _ each]]].
	bold ifFalse:
		[(BitmapFonts at: Family) do:
			[:each | ((each at: 1) = (best at: 1) and: [(each at: 2) not]) ifTrue: [best _ each]]].
	font _ (best at: 3) copy.
	font emphasis: ((bold and: [(best at: 2) not]) ifTrue: [1] ifFalse: [0])
		+ (italic ifTrue: [2] ifFalse: [0]).
	^font!
hexWordIn: aString at: index
	"Answer the word written as four hexadecimal digits from index on."

	| word |
	word _ 0.
	index to: index + 3 do: [:i | word _ word * 16 + (aString at: i) digitValue].
	^word!
nextPoints: step
	"Answer the first size in points from the present one, going by step,
	that gives the text another size on the screen; the present size if
	there is none between 6 and 48 points."

	| now p |
	now _ self sizeShownFor: self points.
	p _ self points.
	[p _ p + step.
	p >= 6 and: [p <= 48]] whileTrue:
		[(self sizeShownFor: p) = now ifFalse: [^p]].
	^self points!
sizeShownFor: points
	"Answer the height in Smalltalk pixels of the strike of the family that
	points points pick."

	| entry |
	(Family notNil and: [BitmapFonts notNil and: [BitmapFonts includesKey: Family]])
		ifFalse: [^points].
	entry _ self bitmapEntryFor: (self pixelsFor: points).
	^entry isNil ifTrue: [points] ifFalse: [entry at: 1]!
pixelsFor: points
	"Answer how many Smalltalk pixels points host points cover: the host's
	Scale setting is host points per Smalltalk pixel. No smaller than the
	smallest legible size."

	| scale |
	scale _ HostSettings at: 'Scale' default: '1'.
	scale _ Integer readFromString: scale.
	(scale isNil or: [scale < 1]) ifTrue: [scale _ 1].
	^(points + (scale // 2) // scale) max: 8!
putFonts: fonts lineGrid: grid baseline: base
	"Put fonts in the text styles' shared array of fonts, and the line
	spacing in every text style that uses it."

	| array |
	array _ DefaultTextStyle fontArray.
	1 to: (fonts size min: array size) do: [:i | array at: i put: (fonts at: i)].
	TextStyle allInstancesDo:
		[:style |
		style fontArray == array ifTrue: [style lineGrid: grid; baseline: base]].
	TextConstants at: #DefaultLineGrid put: grid.
	TextConstants at: #DefaultBaseline put: base!
redisplay
	"Lay all text out again for the fonts now in use, and show every window
	again."

	DisplayText allInstancesDo: [:t | t hostFontsChanged].
	DisplayText allSubInstancesDo: [:t | t hostFontsChanged].
	ParagraphEditor allInstancesDo: [:e | e hostFontsChanged].
	ParagraphEditor allSubInstancesDo: [:e | e hostFontsChanged].
	SwitchView allInstancesDo: [:v | v hostFontsChanged].
	SwitchView allSubInstancesDo: [:v | v hostFontsChanged].
	ScheduledControllers restore! !

!StrikeFont methodsFor: 'host fonts'!
hostName: aString glyphs: aForm xTable: anArray ascent: ascentInteger descent: descentInteger stopConditions: stops
	"Make the receiver a strike of a bitmap family (smalltalk/HostFonts.st):
	characters 0 to 127, the picture for the others after them."

	| widest |
	name _ aString.
	glyphs _ aForm.
	xTable _ anArray.
	stopConditions _ stops.
	type _ 0.
	minAscii _ 0.
	maxAscii _ 127.
	widest _ 0.
	1 to: anArray size - 1 do:
		[:i | widest _ widest max: (anArray at: i + 1) - (anArray at: i)].
	maxWidth _ widest.
	strikeLength _ aForm width.
	ascent _ ascentInteger.
	descent _ descentInteger.
	xOffset _ 0.
	raster _ aForm width + 15 // 16.
	subscript _ (ascentInteger + descentInteger // 4) negated.
	superscript _ ascentInteger + descentInteger // 6 max: 1.
	emphasis _ 0! !

!HostMenuBar class methodsFor: 'starting and stopping'!
start
	"Hide the gray screen and take the commands from the host's menu bar.
	HostMenuBar start
	(smalltalk/HostFonts.st adds the Format menu's commands.)"

	HostViewWindow isOn ifFalse: [^self].
	Messages _ #(restoreDisplay openFileList openBrowser openWorkspace
		openTranscript openSystemWorkspace saveImage quitImage saveAndQuit
		biggerText smallerText chooseFont).
	Prompting _ nil.
	self installEditKeys.
	On _ (self primMenuBar: true) == true! !

!HostMenuBar class methodsFor: 'private'!
primPopUpCheck: anInteger
	"Show item anInteger of the next host pop-up menu checked, as the
	current choice; nil for none. (smalltalk/HostFonts.st, for Choose
	Font.) Answer nil if the host cannot."

	<primitive: 186>
	^nil! !

!HostMenuBar class methodsFor: 'commands'!
run: aSymbol
	"Run the command aSymbol: one of the screen menu's, in the key window,
	or one of the Image menu's.
	(smalltalk/HostFonts.st adds the Format menu's commands.)"

	HostViewWindow selectDisplayFor: HostViewWindow key.
	(#(saveImage quitImage saveAndQuit) includes: aSymbol)
		ifTrue: [^self perform: aSymbol].
	(#(biggerText smallerText chooseFont) includes: aSymbol)
		ifTrue: [^HostFonts perform: aSymbol].
	ScheduledControllers screenController perform: aSymbol! !

!DisplayText methodsFor: 'host fonts'!
hostFontsChanged
	"The fonts changed (smalltalk/HostFonts.st): forget the picture of the
	text."

	form _ nil! !

!Paragraph methodsFor: 'host fonts'!
hostFontsChanged
	"The fonts changed (smalltalk/HostFonts.st): lay the text out again."

	form _ nil.
	(text isNil or: [compositionRectangle isNil]) ifTrue: [^self].
	self composeAll! !

!TextList methodsFor: 'host fonts'!
hostFontsChanged
	"The fonts changed (smalltalk/HostFonts.st): a list has a line per item,
	so only its height changes."

	form _ nil.
	(list isNil or: [compositionRectangle isNil]) ifTrue: [^self].
	compositionRectangle height: textStyle lineGrid * lastLine! !

!SwitchView methodsFor: 'host fonts'!
hostFontsChanged
	"The fonts changed (smalltalk/HostFonts.st): fit a text label to its new
	width and center it again."

	(label isKindOf: Paragraph) ifFalse: [^self].
	label
		compositionRectangle: (0 @ 0 extent: 1000 @ 1000)
		text: label text
		style: label textStyle
		offset: 0 @ 0
		outputMedium: #Display
		fitWidth: true.
	self centerLabel! !

!ParagraphEditor methodsFor: 'host fonts'!
hostFontsChanged
	"The fonts changed (smalltalk/HostFonts.st): find the selection again in
	the paragraph laid out anew."

	paragraph isNil ifTrue: [^self].
	startBlock isNil ifFalse:
		[startBlock _ paragraph characterBlockForIndex: startBlock stringIndex].
	stopBlock isNil ifFalse:
		[stopBlock _ paragraph characterBlockForIndex: stopBlock stringIndex].
	beginTypeInBlock isNil ifFalse:
		[beginTypeInBlock _ paragraph characterBlockForIndex: beginTypeInBlock stringIndex]! !

!HostViewWindow class methodsFor: 'control'!
defaultExtentFor: aView
	"Answer the size of a new window for aView. (smalltalk/HostFonts.st:
	grown with the text's line grid, so that a pane holds as many lines in
	a bigger font as with the image's own fonts, 16 pixels a line.)"

	| grid |
	grid _ (TextConstants at: #DefaultTextStyle) lineGrid max: 16.
	^aView minimumSize max: 480 * grid // 16 @ (320 * grid // 16)! !

!SystemDictionary methodsFor: 'snapshot and quit'!
snapshotAs: imageFilePrefix thenQuit: quitIfTrue
	"Write the OT and Data of this Smalltalk out on an external file.  Answer true if the snapshot was just created.
	(smalltalk/HostWindowing.st adds the first line: the snapshot shrinks
	and grows the real display, not a host window's form.
	smalltalk/HostFonts.st adds HostFonts releaseForSnapshot: the snapshot
	holds the image's own fonts in its text styles; install puts the
	family back.)"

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
	HostFonts releaseForSnapshot.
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

!SystemDictionary methodsFor: 'initialize-release'!
install
	"Get connected back up to the hardware after a snapshot or quit.
	(smalltalk/HostVM.st adds HostVM install: give the VM the settings
	kept in the image. smalltalk/HostWindowing.st adds the first line and
	HostViewWindow install: the restart shows the real display, and opens
	the host windows again. smalltalk/HostMenuBar.st adds HostMenuBar
	install: hide the gray screen again. smalltalk/HostFonts.st adds
	HostFonts install: set the text in the bitmap family again.)"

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
	HostMenuBar install.
	HostFonts install! !

HostMenuBar isOn ifTrue: [HostMenuBar start].
HostFonts install.
Transcript show: (HostFonts isUsingHostFonts
	ifTrue: ['Text in ', HostFonts family, ', ', HostFonts points printString, ' points.']
	ifFalse: ['Text in the image''s own fonts until a bitmap family is filed in.']); cr!
