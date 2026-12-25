INSERT OR REPLACE INTO applications (id,kind,title,organisation,due,description,recipient,status,subject) VALUES
(409902296464162,'internship','Summer intern',NULL,NULL,NULL,NULL,'planning',NULL);
INSERT OR REPLACE INTO assessments (id,course_id,kind,title,weight,due,score,max_score,status,submit_url,handed_file,handed_at,handed_sha) VALUES
(409902296462656,409902296461708,'quiz','Quiz 1',10,'2026-11-02T17:00',17.0,20.0,'graded',NULL,NULL,NULL,NULL),
(409902296462657,409902296461708,'quiz','Quiz 2',15,'2026-11-02T17:00',NULL,20.0,'pending',NULL,NULL,NULL,NULL),
(409902296462658,409902296462655,'quiz','Lab',30,'2026-11-02T17:00',NULL,20.0,'pending',NULL,NULL,NULL,NULL);
INSERT OR REPLACE INTO courses (id,term_id,kind,code,name,credits,target,grade,lecturer_id,icon,hue,folder) VALUES
(409902296461708,409902296457607,'course','AA100','Statics',3,70,NULL,NULL,NULL,NULL,NULL),
(409902296462655,409902296457607,'course','BB200','Programming',3,NULL,NULL,NULL,NULL,NULL,NULL),
(409902296621962,409902296461707,'course','CC300','Desk only',6,NULL,NULL,NULL,NULL,NULL,NULL);
INSERT OR REPLACE INTO cv_entries (id,section_id,parent_id,title,place,starts,ends,bullets,links,assessment_id) VALUES
(409902296464161,409902296464160,NULL,'Site assistant',NULL,'2026-06',NULL,'Checked levels',NULL,NULL);
INSERT OR REPLACE INTO cv_profile (id,name,name_alt,headline,summary,photo) VALUES
(1,'Test Person',NULL,NULL,NULL,NULL);
INSERT OR REPLACE INTO cv_sections (id,title,kind,side,sort) VALUES
(409902296464160,'Experience','entries',0,1);
INSERT OR REPLACE INTO grade_bands (grade,from_percent,points) VALUES
('A',93.0,4.0),
('A-',90.0,3.7),
('B+',87.0,3.3),
('B',83.0,3.0),
('B-',80.0,2.7),
('C+',77.0,2.3),
('C',73.0,2.0),
('C-',70.0,1.7),
('D+',67.0,1.3),
('D',63.0,1.0),
('D-',60.0,0.7),
('F',0.0,0.0);
INSERT OR REPLACE INTO library_items (id,kind,title,creators,year,url,file_path,notes,bibtex,keywords) VALUES
(409902296464158,'book','Mécanique','Sample, A.',2020,NULL,NULL,NULL,NULL,NULL);
INSERT OR REPLACE INTO library_uses (id,item_id,course_id,assessment_id,cite_key,bib_file,in_bib) VALUES
(409902296464159,409902296464158,NULL,409902296462657,NULL,NULL,1);
INSERT OR REPLACE INTO links (id,course_id,assessment_id,application_id,kind,path,spectrum_id,label,tags) VALUES
(409902296462660,409902296461708,NULL,NULL,'folder','/Users/sample/Statics',NULL,NULL,NULL);
INSERT OR REPLACE INTO search_index (area,row_id,text) VALUES
('course',409902296461708,'AA100 Statics'),
('course',409902296462655,'BB200 Programming'),
('assessment',409902296462656,'Quiz 1'),
('assessment',409902296462657,'Quiz 2'),
('assessment',409902296462658,'Lab'),
('link',409902296462660,'Statics'),
('library',409902296464158,'Mécanique book Sample, A. 2020 AA100 Statics Quiz 2'),
('cv_entry',409902296464161,'Site assistant Checked levels'),
('application',409902296464162,'Summer intern'),
('course',409902296621962,'CC300 Desk only');
INSERT OR REPLACE INTO settings (key,value) VALUES
('files.subfolders','["Lectures","Labs"]'),
('sync.folder','SYNC-FOLDER'),
('sync.code','2V80-ABQ5-4W6Y-7G9F-4EZ5-FDZ4-BPMG-PFP3-51RV-E96R-MXYX-1PXQ-WB3G'),
('sync.device','5c22f13f'),
('sync.name','Desk'),
('sync.seq','0'),
('sync.joined','2026-12-26T05:55'),
('sync.hlc','01a2af33a3c5-0000-5c22f13f');
INSERT OR REPLACE INTO steps (id,assessment_id,text,done,position) VALUES
(409902296462659,409902296462657,'Read chapter 3',0,1);
INSERT OR REPLACE INTO study (id,scale) VALUES
(1,'4.0');
INSERT OR REPLACE INTO sync_dirty (tbl,id,col) VALUES
('courses',409902296461708,'target'),
('courses',409902296621962,'*');
INSERT OR REPLACE INTO terms (id,year,name,starts,ends,exam_starts,exam_ends,folder) VALUES
(409902296457607,'Year 1','Semester 1','2026-09-01','2026-12-20','2026-12-07','2026-12-20',NULL),
(409902296461707,'Year 1','Semester 2','2027-01-11','2027-05-10',NULL,NULL,NULL);
