"Builds st80.im: the last step of scripts/make-image.sh, filed in after
smalltalk/HostFiles.st into a fresh copy of the Xerox VirtualImage.

Every --file-in runs in a Process of its own, and a Process that is
preempted goes to the back of its queue, so this one first waits for
HostFiles.st to have opened the sources and changes files. Then it files
in the host files from disk, one after the other in this one Process,
HostFiles.st again first so that its own source is recorded too, empties
the System Transcript and saves the image as st80 (st80.im and
st80.changes) and quits."!

| tries ready |
tries _ 0.
ready _ false.
[ready or: [tries > 100000]] whileFalse:
	[tries _ tries + 1.
	Processor yield.
	ready _ (Smalltalk includesKey: #HostFileDirectory)
		and: [(Disk isKindOf: (Smalltalk at: #HostFileDirectory))
		and: [SourceFiles notNil
		and: [(SourceFiles at: 1) notNil and: [(SourceFiles at: 2) notNil]]]]].
ready
	ifFalse: [Transcript show: 'make-image: the host files never got ready; nothing saved.'; cr]
	ifTrue:
		[10 timesRepeat: [Processor yield].
		#('HostFiles.st' 'HostVM.st' 'HostTime.st' 'HostClipboard.st'
			'HostScrolling.st' 'HostWindows.st' 'HostWindowing.st' 'HostMenuBar.st'
			'HostFonts.st' 'HostBitmapFonts.st' 'HostBitmapSpleen.st'
			'HostBitmapCozette.st' 'HostBitmapTamsyn.st' 'HostBitmapGohuFont.st'
			'HostPreferences.st')
			do: [:each | (FileStream oldFileNamed: each) fileIn].
		(Transcript respondsTo: #clear) ifTrue: [Transcript clear].
		Smalltalk saveAs: 'st80' thenQuit: true]!
